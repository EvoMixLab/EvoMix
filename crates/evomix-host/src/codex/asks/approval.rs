//! What Codex wants a person to allow.

use evomix_protocol::{Action, Approval, FileEdit, Grant};

use super::fields::{Fields, Unclear};
use super::rights;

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

pub fn command(method: &str, mut fields: Fields) -> Result<Approval, Unclear> {
    let kind: Option<String> = fields.take("kind")?;
    let is_remembered = match kind.as_deref() {
        None | Some("command") => true,
        // The company behind the account wants a new decision each time.
        Some("humanCommand") => false,
        Some(kind) => return Err(Unclear::Unknown(format!("{method} of the kind {kind}"))),
    };
    let (command, shell) = without_shell(fields.need("command")?);
    let folder: String = fields.need("cwd")?;
    let profile: Option<Fields> = fields.take("additionalPermissions")?;
    let (rights, mut details) = rights::read(profile.unwrap_or_default())?;
    details.extend(others(fields).details());
    let same = Grant::SameCommand {
        folder: Some(folder.clone()),
    };
    Ok(Approval {
        action: Action::Command {
            command,
            folder,
            shell,
            rights,
        },
        details,
        grants: is_remembered.then_some(same).into_iter().collect(),
        only_subagent: false,
    })
}

pub fn files(fields: Fields, files: Vec<FileEdit>, has_reason: bool) -> Result<Approval, Unclear> {
    if files.is_empty() {
        let missing = "Codex has not said what it wants to change in which files.";
        return Err(Unclear::Incomplete(missing.to_owned()));
    }
    // Codex forgets the permission if it has given a reason.
    let same = (!has_reason).then_some(Grant::SameFiles);
    Ok(Approval {
        action: Action::Files(files),
        details: others(fields).details().collect(),
        grants: same.into_iter().collect(),
        only_subagent: false,
    })
}

/// What the person has to see besides.
fn others(mut fields: Fields) -> Fields {
    fields.leave_out(NOT_SHOWN);
    if fields.is("environmentId", "local") {
        fields.leave_out(&["environmentId"]);
    }
    fields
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
