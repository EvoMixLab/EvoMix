//! What Claude Code wants to do, as a person sees it.

use std::path::Path;

use evomix_protocol::{Action, Detail, EditKind, FileEdit};

use super::change::replaced;
use crate::difference::whole;
use crate::fields::{Fields, Unclear};

/// These only say something if they are on.
const FLAGS: [&str; 3] = [
    "replace_all",
    "run_in_background",
    "dangerouslyDisableSandbox",
];

/// `folder` is where Claude Code works at the moment. What it says besides the action becomes details.
pub fn read(
    tool: &str,
    mut input: Fields,
    folder: Option<&str>,
) -> Result<(Action, Vec<Detail>), Unclear> {
    let folder = folder.ok_or_else(|| Unclear::missing("cwd"));
    let action = match tool {
        "Bash" => Action::Command {
            command: input.need("command")?,
            folder: folder?.to_owned(),
            shell: None,
            rights: Vec::new(),
        },
        "Write" | "Edit" => Action::Files(vec![file(tool, &mut input)?]),
        "Read" => Action::Read(input.need("file_path")?),
        "Glob" | "Grep" => Action::Read(place(input.take("path")?, folder?)),
        "WebFetch" => Action::Fetch {
            address: input.need("url")?,
        },
        "ExitPlanMode" => Action::Plan {
            text: input.need("plan")?,
            file: input.take("planFilePath")?,
        },
        _ => return Ok((other(tool, input), Vec::new())),
    };
    for flag in FLAGS {
        if *input.get(flag) == false {
            input.leave_out(&[flag]);
        }
    }
    Ok((action, input.all()))
}

/// The host looks at the disk for the rest, also whether a new file is there already.
fn file(tool: &str, input: &mut Fields) -> Result<FileEdit, Unclear> {
    let path = input.need("file_path")?;
    let (kind, difference) = if tool == "Write" {
        let text: String = input.need("content")?;
        (EditKind::Create, whole(&text, '+'))
    } else {
        let old: String = input.need("old_string")?;
        let new: String = input.need("new_string")?;
        if old.is_empty() {
            (EditKind::Create, whole(&new, '+'))
        } else {
            (EditKind::Change, replaced(&old, &new))
        }
    };
    Ok(FileEdit {
        path,
        leads_to: None,
        is_outside: false,
        kind,
        difference,
        not_compared: None,
    })
}

/// Claude Code searches in its folder, unless it names another place. `~` is the home folder for it.
fn place(path: Option<String>, folder: &str) -> String {
    match path {
        Some(path) if path.starts_with('~') => path,
        Some(path) => Path::new(folder).join(path).display().to_string(),
        None => folder.to_owned(),
    }
}

/// A tool of an MCP server is called `mcp__<server>__<tool>`.
fn other(tool: &str, input: Fields) -> Action {
    let parts = tool.strip_prefix("mcp__");
    let parts = parts.and_then(|parts| parts.split_once("__"));
    let parts = parts.filter(|(server, name)| !server.is_empty() && !name.is_empty());
    let (server, name) = parts.map_or((None, tool), |(server, name)| (Some(server), name));
    Action::Tool {
        server: server.map(ToOwned::to_owned),
        name: name.to_owned(),
        about: None,
        input: input.all(),
    }
}
