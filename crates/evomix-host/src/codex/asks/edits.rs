//! The changes to files that Codex wants to make, as a person sees them.

use evomix_protocol::{Detail, EditKind, FileEdit};

use super::fields::{Fields, Unclear};

/// What changes nothing about what the person allows.
const NOT_SHOWN: &[&str] = &["type", "id", "status", "startedAtMs", "completedAtMs"];

/// The changes of a call, and what else Codex says about them.
pub fn read(mut item: Fields) -> Result<(Vec<FileEdit>, Vec<Detail>), Unclear> {
    let changes: Option<Vec<Fields>> = item.take("changes")?;
    item.leave_out(NOT_SHOWN);
    let mut details: Vec<Detail> = item.details().collect();
    let mut edits = Vec::new();
    for change in changes.into_iter().flatten() {
        edits.push(edit(change, &mut details)?);
    }
    if edits.is_empty() {
        let missing = "Codex has not said what it wants to change in which files.";
        return Err(Unclear::Incomplete(missing.to_owned()));
    }
    Ok((edits, details))
}

/// The host looks at the disk for the rest.
fn edit(mut change: Fields, details: &mut Vec<Detail>) -> Result<FileEdit, Unclear> {
    let path: String = change.need("path")?;
    let text: String = change.need("diff")?;
    let mut more: Fields = change.need("kind")?;
    let kind: String = more.need("type")?;
    let (kind, difference) = match kind.as_str() {
        "add" => (EditKind::Create, whole(&text, '+')),
        "delete" => (EditKind::Delete, whole(&text, '-')),
        "update" => match more.take::<String>("move_path")? {
            None => (EditKind::Change, separated(&text)),
            Some(to) => {
                // Codex adds this to the difference.
                let end = format!("\n\nMoved to: {to}");
                let text = text.strip_suffix(&end).unwrap_or(&text);
                (EditKind::Move { to }, separated(text))
            }
        },
        _ => return Err(Unclear::Unknown(format!("a change of the kind {kind}"))),
    };
    details.extend(more.details().chain(change.details()));
    Ok(FileEdit {
        path,
        leads_to: None,
        is_outside: false,
        kind,
        difference,
        not_compared: None,
    })
}

/// The difference between nothing and this text, or the other way round.
fn whole(text: &str, sign: char) -> String {
    if text.is_empty() {
        return String::new();
    }
    let lines = match text.split_inclusive('\n').count() {
        1 => "1".to_owned(),
        count => format!("1,{count}"),
    };
    let mut difference = match sign {
        '+' => format!("@@ -0,0 +{lines} @@\n"),
        _ => format!("@@ -{lines} +0,0 @@\n"),
    };
    for line in text.split_inclusive('\n') {
        difference.push(sign);
        difference.push_str(line);
    }
    if !text.ends_with('\n') {
        difference.push_str("\n\\ No newline at end of file\n");
    }
    difference
}

/// For Codex a line also ends with a carriage return alone, and the next one comes right behind it.
/// Without a line of its own, its sign would look like a part of the text.
fn separated(mut difference: &str) -> String {
    let mut separated = String::with_capacity(difference.len());
    while let Some(end) = difference.find('\r') {
        let (line, rest) = difference.split_at(end + 1);
        separated.push_str(line);
        if !rest.starts_with('\n') {
            separated.push('\n');
        }
        difference = rest;
    }
    separated.push_str(difference);
    separated
}
