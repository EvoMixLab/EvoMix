//! What Claude Code wants to do, as a person sees it.

use std::path::Path;

use evomix_protocol::{Action, Detail, EditKind, FileEdit};
use serde_json::Value;

use super::change::replaced;
use crate::difference::whole;
use crate::fields::{Fields, Unclear};

/// These only say something if they are on.
const FLAGS: [&str; 3] = [
    "replace_all",
    "run_in_background",
    "dangerouslyDisableSandbox",
];

/// `folder` is where Claude Code works at the moment, and `server` has what it says about the MCP server
/// of the tool. What it says besides the action becomes details.
pub fn read(
    tool: &str,
    mut input: Fields,
    folder: Option<&str>,
    server: Option<Fields>,
) -> Result<(Action, Vec<Detail>), Unclear> {
    if let Some(server) = server {
        return of_server(tool, input, server);
    }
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
        "Glob" if says_where(input.get("pattern")) => Action::Read(input.need("pattern")?),
        "Glob" | "Grep" => Action::Read(place(input.take("path")?, folder?)),
        "WebFetch" => Action::Fetch {
            address: input.need("url")?,
        },
        "ExitPlanMode" => Action::Plan {
            text: input.need("plan")?,
            file: input.take("planFilePath")?,
        },
        // Nobody knows here whether the folder matters to it.
        _ => {
            let folder = Detail {
                name: "cwd".to_owned(),
                value: folder?.to_owned(),
            };
            return Ok((other(None, tool, input), vec![folder]));
        }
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
        let mut old: String = input.need("old_string")?;
        let new: String = input.need("new_string")?;
        if old.is_empty() {
            (EditKind::Create, whole(&new, '+'))
        } else {
            // Then Claude Code removes the line break behind the old text too, if there is one.
            if new.is_empty() && !old.ends_with('\n') {
                old.push('\n');
            }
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

/// Whether the pattern itself says where to look, whatever the folder is.
fn says_where(pattern: &Value) -> bool {
    let pattern = pattern.as_str();
    pattern.is_some_and(|pattern| pattern.starts_with(['/', '~']))
}

/// The tool is called `mcp__<server>__<tool>`, with `_` in place of some letters of the server.
fn of_server(
    tool: &str,
    input: Fields,
    mut server: Fields,
) -> Result<(Action, Vec<Detail>), Unclear> {
    let name: String = server.need("name")?;
    let stays = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
    let prefix = format!("mcp__{}__", name.replace(|letter| !stays(letter), "_"));
    let own_name = tool.strip_prefix(&prefix).unwrap_or(tool);
    Ok((
        other(Some(name), own_name, input),
        server.details().collect(),
    ))
}

fn other(server: Option<String>, name: &str, input: Fields) -> Action {
    Action::Tool {
        server,
        name: name.to_owned(),
        about: None,
        input: input.all(),
    }
}
