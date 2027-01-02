//! What a change makes out of a file. The hook of Claude Code only has the pieces of an edit, and Claude Code
//! does more with them than they say. Everything here was measured with the real one.

use std::borrow::Cow;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use agent_client_protocol::v1::schema::{Diff, RequestPermissionRequest, ToolCallContent};
use rustix::fs::OFlags;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::time::Instant;

use super::reads::{DISKS, LIMIT, UNCLEAR, real};
use crate::acp::permissions::PermissionContext;

/// The most bytes of a file before the change, and after it.
const LARGEST: usize = 4 << 20;

/// If a file begins with this, it stays there.
const BYTE_ORDER_MARK: char = '\u{feff}';

/// How many bytes of a file Claude Code looks at to tell which line ends it has.
const SAMPLE: usize = 4096;

/// Why nobody can tell what a change makes out of its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum NoDiff {
    TooBig,
    NotText,
    /// The file does not have the old text like this. Claude Code also finds it with other quotes.
    NotFound,
    NotReadable,
    /// The two versions that were tried do different things, or nobody would see all that happens.
    Unclear,
}

/// What the two tools get, by their names.
#[derive(Deserialize)]
enum Input {
    Write {
        file_path: String,
        content: String,
    },
    Edit {
        file_path: String,
        old_string: String,
        new_string: String,
        #[serde(default)]
        replace_all: bool,
    },
}

/// Adds the whole file before and after the change, or why nobody knows that.
pub(super) async fn add_difference(
    request: &mut RequestPermissionRequest,
    context: &PermissionContext,
) {
    let tool = context.tool_name.as_str();
    if !["Write", "Edit"].contains(&tool) {
        return;
    }
    let found = match Input::deserialize(json!({ tool: context.tool_input })) {
        Ok(input) => {
            let found = DISKS.ask(Instant::now() + LIMIT, || input.difference());
            found.await.unwrap_or(Err(NoDiff::NotReadable))
        }
        Err(_) => Err(NoDiff::Unclear),
    };
    match found {
        Ok(diff) => request.tool_call.fields.content = Some(vec![ToolCallContent::Diff(diff)]),
        Err(reason) => {
            let meta = request.meta.get_or_insert_default();
            meta.insert("evomix/noDiff".to_owned(), json!(reason));
        }
    }
}

impl Input {
    fn difference(self) -> Result<Diff, NoDiff> {
        let (path, before, after) = match self {
            Self::Write { file_path, content } => {
                let before = read(Path::new(&file_path))?;
                let after = written(before.as_deref().unwrap_or_default(), content);
                (file_path, before, after)
            }
            Self::Edit {
                file_path,
                old_string,
                new_string,
                replace_all,
            } => {
                let before = read(Path::new(&file_path))?;
                let text = before.as_deref().unwrap_or_default();
                let after = edited(text, &old_string, &new_string, replace_all)?;
                (file_path, before, after)
            }
        };
        if after.len() > LARGEST {
            return Err(NoDiff::TooBig);
        }
        Ok(Diff::new(path, after).old_text(before))
    }
}

/// `None` if nothing is there.
fn read(path: &Path) -> Result<Option<String>, NoDiff> {
    // Claude Code never asks with another one.
    if !path.is_absolute() || path.iter().any(|part| part == "..") {
        return Err(NoDiff::Unclear);
    }
    let unreadable = |_| NoDiff::NotReadable;
    let place = real(path, &UNCLEAR).map_err(unreadable)?;
    let about = match fs::metadata(&place) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        about => about.map_err(unreadable)?,
    };
    if !about.is_file() {
        return Err(NoDiff::NotReadable);
    }
    // There can be a pipe by now, which would wait for a writer.
    let flags = OFlags::NONBLOCK.bits().cast_signed();
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(place);
    let mut bytes = Vec::new();
    let most = LARGEST as u64 + 1;
    let read = file.and_then(|file| file.take(most).read_to_end(&mut bytes));
    read.map_err(unreadable)?;
    if bytes.len() > LARGEST {
        return Err(NoDiff::TooBig);
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Ok(Some(text)),
        _ => Err(NoDiff::NotText),
    }
}

/// What `Write` puts in place of the text of a file.
fn written(file: &str, mut text: String) -> String {
    if file.starts_with(BYTE_ORDER_MARK) && !text.starts_with(BYTE_ORDER_MARK) {
        text.insert(0, BYTE_ORDER_MARK);
    }
    text
}

/// What `Edit` makes out of the text of a file.
fn edited(file: &str, old: &str, new: &str, is_everywhere: bool) -> Result<String, NoDiff> {
    // In such a file, Claude Code looks for a text with plain line ends, and writes those of the file.
    let has_windows_ends = has_windows_ends(file)?;
    if old.contains('\r') || new.contains('\r') {
        return Err(NoDiff::Unclear);
    }
    let plain = if has_windows_ends {
        Cow::Owned(file.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(file)
    };
    let changed = if old.is_empty() {
        filled(&plain, new)?
    } else {
        replaced(&plain, old, new, is_everywhere)?
    };
    Ok(if has_windows_ends {
        changed.replace('\n', "\r\n")
    } else {
        changed
    })
}

/// Claude Code does not ask if there is anything but blanks in the file.
fn filled(file: &str, new: &str) -> Result<String, NoDiff> {
    let text = file.strip_prefix(BYTE_ORDER_MARK).unwrap_or(file);
    let is_blank = text.trim().is_empty();
    is_blank
        .then(|| written(file, new.to_owned()))
        .ok_or(NoDiff::Unclear)
}

fn replaced(plain: &str, old: &str, new: &str, is_everywhere: bool) -> Result<String, NoDiff> {
    let count = plain.matches(old).count();
    if count == 0 {
        return Err(NoDiff::NotFound);
    }
    if count > 1 && !is_everywhere {
        return Err(NoDiff::Unclear);
    }
    if count.saturating_mul(new.len()) > LARGEST {
        return Err(NoDiff::TooBig);
    }
    // With nothing in place of the old text, the line break behind it goes too. If the file has the two
    // together anywhere, the old text stays wherever it has none.
    let with_break = format!("{old}\n");
    let takes_break = new.is_empty() && !old.ends_with('\n') && plain.contains(&with_break);
    let gone = if takes_break {
        with_break.as_str()
    } else {
        old
    };
    Ok(plain.replacen(gone, new, if is_everywhere { count } else { 1 }))
}

/// Fails if the file has different line ends. And if its first line is so long that Claude Code does not see
/// them, all of them become plain ones.
fn has_windows_ends(file: &str) -> Result<bool, NoDiff> {
    let pairs = file.matches("\r\n").count();
    if pairs == 0 {
        return Ok(false);
    }
    let [returns, feeds] = ['\r', '\n'].map(|letter| file.matches(letter).count());
    let is_all = returns == pairs && feeds == pairs;
    let is_seen = file.find('\n').is_some_and(|place| place < SAMPLE);
    (is_all && is_seen).then_some(true).ok_or(NoDiff::Unclear)
}

#[cfg(test)]
mod tests;
