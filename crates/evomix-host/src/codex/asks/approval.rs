//! What Codex wants a person to allow.

use evomix_protocol::{Action, Approval, Detail, Grant};
use serde_json::Value;

use super::form::{FILES, RIGHTS, TOOL};
use super::{edits, rights, tool};
use crate::codex::calls::Calls;
use crate::fields::{Fields, Unclear};

/// What changes nothing about what the person allows. The last ones would write into the files of
/// Codex, which EvoMix never offers.
const NOT_SHOWN: &[&str] = &[
    "startedAtMs",
    "approvalId",
    "isBlocking",
    "commandActions",
    "availableDecisions",
    "proposedExecpolicyAmendment",
    "proposedNetworkPolicyAmendments",
];

/// Nobody but the system can put a program there, so its name says which one it is.
const SHELLS: [&str; 6] = [
    "/bin/zsh",
    "/bin/bash",
    "/bin/sh",
    "/usr/bin/zsh",
    "/usr/bin/bash",
    "/usr/bin/sh",
];

pub struct Wanted {
    /// The tool call that waits, as far as Codex names it.
    pub item: Option<String>,
    pub reason: Option<String>,
    pub approval: Approval,
}

pub fn read(
    method: &str,
    mut fields: Fields,
    thread: &str,
    calls: &Calls,
) -> Result<Wanted, Unclear> {
    if method == TOOL {
        return tool::read(fields, thread, calls);
    }
    let item: String = fields.need("itemId")?;
    let reason: Option<String> = fields.take("reason")?;
    let approval = match method {
        FILES => files(fields, calls.changes(thread, &item), reason.is_some())?,
        RIGHTS => more_rights(fields)?,
        _ => command(method, fields, &calls.program(thread, &item))?,
    };
    Ok(Wanted {
        item: Some(item),
        reason,
        approval,
    })
}

pub fn approval(action: Action, details: Vec<Detail>, grant: Option<Grant>) -> Approval {
    Approval {
        action,
        details,
        grants: grant.into_iter().collect(),
        only_subagent: false,
    }
}

/// Codex also asks in this form for an input and for a connection.
fn command(method: &str, mut fields: Fields, call: &Value) -> Result<Approval, Unclear> {
    let kind: Option<String> = fields.take("kind")?;
    let is_remembered = match kind.as_deref() {
        None | Some("command") => true,
        // The company behind the account wants a new decision each time.
        Some("humanCommand") => false,
        Some("writeStdin") => return input(fields, call),
        Some(kind) => return Err(Unclear::Unknown(format!("{method} of the kind {kind}"))),
    };
    if let Some(target) = fields.take("networkApprovalContext")? {
        return connection(fields, target, is_remembered);
    }
    let (command, shell) = without_shell(fields.need("command")?);
    let folder: String = fields.need("cwd")?;
    let profile: Option<Fields> = fields.take("additionalPermissions")?;
    let (rights, mut details) = rights::read(profile.unwrap_or_default())?;
    details.extend(others(fields));
    let same = Grant::SameCommand {
        folder: Some(folder.clone()),
    };
    let action = Action::Command {
        command,
        folder,
        shell,
        rights,
    };
    Ok(approval(action, details, is_remembered.then_some(same)))
}

/// Codex writes an input like a command: `write_stdin --session-id 7 'yes'`. `call` is what it has said
/// about the program that the input is for.
fn input(mut fields: Fields, call: &Value) -> Result<Approval, Unclear> {
    let line: String = fields.need("command")?;
    let words = shlex::split(&line).unwrap_or_default();
    let (process, text) = match words.as_slice() {
        [name, option, process, text] if name == "write_stdin" && option == "--session-id" => {
            (process, text)
        }
        _ => return Err(Unclear::unreadable("command")),
    };
    // Codex says which process it is only of a program that did not need a yes.
    let is_other = |known: &str| known != process;
    let program = call["command"].as_str();
    let program = program.filter(|_| !call["processId"].as_str().is_some_and(is_other));
    let Some(program) = program else {
        let missing = "Codex has not said which program gets this text.";
        return Err(Unclear::Incomplete(missing.to_owned()));
    };
    let action = Action::Input {
        text: text.clone(),
        program: without_shell(program.to_owned()).0,
    };
    Ok(approval(action, others(fields).collect(), None))
}

fn connection(
    fields: Fields,
    mut target: Fields,
    is_remembered: bool,
) -> Result<Approval, Unclear> {
    let action = Action::Connect {
        host: target.need("host")?,
        protocol: target.need("protocol")?,
    };
    let details = target.details().chain(others(fields)).collect();
    let same = is_remembered.then_some(Grant::SameAddress);
    Ok(approval(action, details, same))
}

/// Codex only names the call in its request, so `item` is what it has said about this before.
fn files(fields: Fields, item: Value, has_reason: bool) -> Result<Approval, Unclear> {
    let item: Fields = serde_json::from_value(item).unwrap_or_default();
    let (files, mut details) = edits::read(item)?;
    // Codex forgets the permission if it has given a reason. With a folder, it would be for all of it.
    let is_remembered = !has_reason && fields.get("grantRoot").is_null();
    details.extend(others(fields));
    let same = is_remembered.then_some(Grant::SameFiles);
    Ok(approval(Action::Files(files), details, same))
}

fn more_rights(mut fields: Fields) -> Result<Approval, Unclear> {
    let (rights, mut details) = rights::read(fields.need("permissions")?)?;
    if rights.is_empty() {
        let missing = "Codex has not said which rights it wants.";
        return Err(Unclear::Incomplete(missing.to_owned()));
    }
    details.extend(others(fields));
    let action = Action::Rights(rights);
    Ok(approval(action, details, Some(Grant::SameRights)))
}

/// What the person has to see besides.
pub fn others(mut fields: Fields) -> impl Iterator<Item = Detail> {
    fields.leave_out(NOT_SHOWN);
    if fields.get("environmentId") == "local" {
        fields.leave_out(&["environmentId"]);
    }
    fields.details()
}

/// Codex runs a command as `/bin/zsh -lc '…'`. Every other form stays as it is.
fn without_shell(line: String) -> (String, Option<String>) {
    let words = shlex::split(&line).unwrap_or_default();
    if let [shell, option, command] = words.as_slice()
        && SHELLS.contains(&shell.as_str())
        && option == "-lc"
        && shlex::try_join([shell, "-lc", command]).is_ok_and(|joined| joined == line)
    {
        return (command.clone(), Some(shell.clone()));
    }
    (line, None)
}
