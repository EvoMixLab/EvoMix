//! What Claude Code wants to do, as a person sees it.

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

/// What the server says about places.
pub struct Place<'server> {
    /// Where Claude Code works at the moment.
    pub folder: Option<&'server str>,
    /// The real file or folder that it wants to read.
    pub reads: Option<String>,
}

/// `server` has what Claude Code says about the MCP server of the tool. What it says besides the action
/// becomes details.
pub fn read(
    tool: &str,
    mut input: Fields,
    place: Place,
    server: Option<Fields>,
) -> Result<(Action, Vec<Detail>), Unclear> {
    if let Some(server) = server {
        return of_server(tool, input, server);
    }
    let folder = place.folder.ok_or_else(|| Unclear::missing("cwd"));
    let action = match tool {
        "Bash" => Action::Command {
            command: input.need("command")?,
            folder: folder?.to_owned(),
            shell: None,
            rights: Vec::new(),
        },
        "Write" | "Edit" => Action::Files(vec![file(tool, &mut input)?]),
        "Read" => reading(&mut input, "file_path", None, place.reads)?,
        "Glob" if says_where(input.get("pattern")) => {
            reading(&mut input, "pattern", None, place.reads)?
        }
        "Glob" | "Grep" => reading(&mut input, "path", Some(folder?), place.reads)?,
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
    let path: String = input.need("file_path")?;
    if !is_whole(&path) {
        return Err(leads_nowhere(&path));
    }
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

/// Claude Code always asks with such a path. Nobody has tried where it would write with another one, and the
/// host would look for that in the folder of the session.
fn is_whole(path: &str) -> bool {
    let is_blank = |letter: char| letter.is_whitespace() || letter == '\u{feff}';
    path.starts_with('/') && !path.ends_with(is_blank) && path.split('/').all(|part| part != "..")
}

fn leads_nowhere(path: &str) -> Unclear {
    Unclear::Unknown(format!("It is not clear where {path} leads."))
}

/// The person sees the `real` place. What Claude Code calls it stays as a detail if that is another path,
/// such as the one of a link. Without this `field` it means `folder`.
fn reading(
    input: &mut Fields,
    field: &str,
    folder: Option<&str>,
    real: Option<String>,
) -> Result<Action, Unclear> {
    let named = input.get(field).as_str().or(folder);
    let named = named.ok_or_else(|| Unclear::missing(field))?;
    let real = real.ok_or_else(|| leads_nowhere(named))?;
    if *input.get(field) == *real {
        input.leave_out(&[field]);
    }
    Ok(Action::Read(real))
}

/// Whether the pattern itself says where to search, whatever the path is. With a blank in front, this is
/// not clear.
fn says_where(pattern: &Value) -> bool {
    let pattern = pattern.as_str();
    pattern.is_some_and(|pattern| pattern.trim_start().starts_with('/'))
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
