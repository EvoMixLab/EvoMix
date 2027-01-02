//! What Claude Code wants to do, as a person sees it.

use agent_client_protocol::v1::schema::Diff;
use evomix_protocol::{Action, Detail, EditKind, FileEdit, NotCompared};
use serde_json::Value;

use super::change::replaced;
use crate::difference::whole;
use crate::fields::{Fields, Unclear};

/// In a longer line, nobody finds what is different.
const LONG_LINE: usize = 2_000;

/// These only say something if they are on.
const FLAGS: [&str; 3] = [
    "replace_all",
    "run_in_background",
    "dangerouslyDisableSandbox",
];

/// What the server has found out.
pub struct Found<'server> {
    /// Where Claude Code works at the moment.
    pub folder: Option<&'server str>,
    /// The real file or folder that it wants to read.
    pub reads: Option<String>,
    /// The whole file before and after the change.
    pub files: Option<&'server Diff>,
    /// Why there is none.
    pub not_compared: Option<NotCompared>,
}

/// `server` has what Claude Code says about the MCP server of the tool. What it says besides the action
/// becomes details.
pub fn read(
    tool: &str,
    mut input: Fields,
    found: Found,
    server: Option<Fields>,
) -> Result<(Action, Vec<Detail>), Unclear> {
    if let Some(server) = server {
        return of_server(tool, input, server);
    }
    let folder = found.folder.ok_or_else(|| Unclear::missing("cwd"));
    let action = match tool {
        "Bash" => Action::Command {
            command: input.need("command")?,
            folder: folder?.to_owned(),
            shell: None,
            rights: Vec::new(),
        },
        "Write" | "Edit" => Action::Files(vec![file(tool, &mut input, found)?]),
        "NotebookEdit" => Action::Files(vec![notebook(&mut input)?]),
        "Read" => reading(&mut input, "file_path", None, found.reads)?,
        "Glob" if says_where(input.get("pattern")) => {
            reading(&mut input, "pattern", None, found.reads)?
        }
        "Glob" | "Grep" => reading(&mut input, "path", Some(folder?), found.reads)?,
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

/// The host looks at the disk for the rest. If a file is there, it compares that with the new one.
fn file(tool: &str, input: &mut Fields, found: Found) -> Result<FileEdit, Unclear> {
    let path = whole_path(input, "file_path")?;
    let (kind, difference) = if tool == "Write" {
        let text = new_text(input, "content")?;
        let text = found.files.map_or(&text, |files| &files.new_text);
        (EditKind::Create, whole(text, '+'))
    } else if let Some(files) = found.files {
        if is_easy_to_find(input, files) {
            input.leave_out(&["old_string", "new_string"]);
        }
        (EditKind::Create, whole(&files.new_text, '+'))
    } else {
        edited(input)?
    };
    Ok(FileEdit {
        path,
        leads_to: None,
        is_outside: false,
        kind,
        difference,
        not_compared: found.not_compared,
    })
}

fn edited(input: &mut Fields) -> Result<(EditKind, String), Unclear> {
    let mut old: String = input.need("old_string")?;
    let new: String = input.need("new_string")?;
    if old.is_empty() {
        return Ok((EditKind::Create, whole(&new, '+')));
    }
    // Then Claude Code removes the line break behind the old text too, if there is one.
    if new.is_empty() && !old.ends_with('\n') {
        old.push('\n');
    }
    Ok((EditKind::Change, replaced(&old, &new)))
}

/// Otherwise the two texts of the edit stay as details, next to the difference of the whole file.
fn is_easy_to_find(edit: &Fields, files: &Diff) -> bool {
    let before = files.old_text.as_deref().unwrap_or_default();
    let mut lines = before.lines().chain(files.new_text.lines());
    *edit.get("replace_all") != true && lines.all(|line| line.len() <= LONG_LINE)
}

/// The difference shows it. But no line says that it is empty, so then it stays as a detail.
fn new_text(input: &mut Fields, name: &str) -> Result<String, Unclear> {
    if *input.get(name) == "" {
        return Ok(String::new());
    }
    input.need(name)
}

/// The person sees the new text of the cell, because nobody works out the whole file. Which cell it is stays
/// as a detail.
fn notebook(input: &mut Fields) -> Result<FileEdit, Unclear> {
    if input.get("edit_mode").is_null() {
        // That is what it means, and otherwise nobody would see that the old text goes.
        input.set("edit_mode", "replace");
    }
    let is_deleted = *input.get("edit_mode") == "delete";
    let source = if is_deleted {
        String::new()
    } else {
        new_text(input, "new_source")?
    };
    Ok(FileEdit {
        path: whole_path(input, "notebook_path")?,
        leads_to: None,
        is_outside: false,
        kind: EditKind::Change,
        difference: replaced("", &source),
        not_compared: Some(NotCompared::Unclear),
    })
}

/// Claude Code always asks with such a path. Nobody has tried where it would write with another one, and the
/// host would look for that in the folder of the session.
fn whole_path(input: &mut Fields, name: &str) -> Result<String, Unclear> {
    let path: String = input.need(name)?;
    let is_blank = |letter: char| letter.is_whitespace() || letter == '\u{feff}';
    let is_whole = path.starts_with('/')
        && !path.ends_with(is_blank)
        && path.split('/').all(|part| part != "..");
    if is_whole {
        Ok(path)
    } else {
        Err(leads_nowhere(&path))
    }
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

/// Whether the pattern itself says where to search, whatever the path is.
fn says_where(pattern: &Value) -> bool {
    let pattern = pattern.as_str();
    pattern.is_some_and(|pattern| pattern.starts_with('/'))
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
