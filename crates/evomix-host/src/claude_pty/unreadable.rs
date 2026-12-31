//! Lines of Claude Code that cannot be read as they are.

use super::jsonl::RawLine;

/// A line of the transcript that cannot be read, even after a character that Claude Code cut in
/// half is repaired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// What is wrong with the line, in words for the person.
    pub message: String,
}

/// Reads a line; a character that Claude Code cut in the middle of an emoji is repaired only when
/// the line does not read as it is.
pub(super) fn parse(line: &[u8]) -> Result<RawLine, Unreadable> {
    if let Ok(raw) = RawLine::from_slice(line) {
        return Ok(raw);
    }
    let text = String::from_utf8_lossy(line);
    let repaired = without_half_characters(&text);
    RawLine::from_str(&repaired).map_err(|error| Unreadable {
        message: complaint(&error),
    })
}

/// Claude Code cuts some texts in the middle of an emoji, and the half that is left, such as
/// `\ud83d`, does not fit into a Rust string.
pub(super) fn without_half_characters(line: &str) -> String {
    let mut repaired = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('\\') {
        let (before, escape) = rest.split_at(start);
        repaired.push_str(before);
        let next = escape.get(6..).and_then(code_unit);
        let (length, is_half) = match (code_unit(escape), next) {
            (Some(0xd800..=0xdbff), Some(0xdc00..=0xdfff)) => (12, false),
            (Some(0xd800..=0xdfff), _) => (6, true),
            // The second backslash of `\\` starts no escape of its own.
            _ => (1 + escape.chars().nth(1).map_or(0, char::len_utf8), false),
        };
        let (escape, after) = escape.split_at(length);
        repaired.push_str(if is_half { "\u{fffd}" } else { escape });
        rest = after;
    }
    repaired.push_str(rest);
    repaired
}

/// The value of an escape such as `\u00e9` at the start of the text.
fn code_unit(text: &str) -> Option<u16> {
    let digits = text.strip_prefix("\\u")?.get(..4)?;
    u16::from_str_radix(digits, 16).ok()
}

/// What to say about a line that cannot be read: its text and values are not quoted, because they
/// can hold command output that must stay out of error messages.
fn complaint(error: &serde_json::Error) -> String {
    if error.is_data() {
        format!(
            "EvoMix cannot read a line from Claude Code at column {}",
            error.column()
        )
    } else {
        "Claude Code wrote a line that is not JSON".to_owned()
    }
}
