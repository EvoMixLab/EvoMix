//! How a change compares with the file that it would change: the difference between the two whole
//! texts, or the reason why they cannot be compared.

use std::fs;
use std::path::Path;
use std::time::Duration;

use evomix_protocol::NotCompared;

use super::diff::unified;

/// Files larger than this are not compared.
const LARGEST: u64 = 4 * 1024 * 1024;
/// How long the search for the smallest difference may take.
const BUDGET: Duration = Duration::from_millis(200);

/// The difference from the file to the new text. Without one, the reason says why there is none.
pub(super) fn compare(old: &Path, new: &str) -> (String, Option<NotCompared>) {
    let Ok(metadata) = fs::metadata(old) else {
        return (String::new(), Some(NotCompared::NotReadable));
    };
    if metadata.len() > LARGEST || new.len() as u64 > LARGEST {
        return (String::new(), Some(NotCompared::TooBig));
    }
    let Ok(bytes) = fs::read(old) else {
        return (String::new(), Some(NotCompared::NotReadable));
    };
    match std::str::from_utf8(&bytes) {
        Ok(text) if !text.contains('\0') => (unified(text, new, BUDGET), None),
        _ => (String::new(), Some(NotCompared::NotText)),
    }
}

/// The text of a new file, from the difference that the adapter states, in which every line of the
/// text starts with `+`. A `\` line says that the text before it has no line end at its end. Other
/// lines, such as hunk headers, are left out.
pub(super) fn added_text(difference: &str) -> String {
    let mut text = String::new();
    for line in difference.split_inclusive('\n') {
        if let Some(content) = line.strip_prefix('+') {
            text.push_str(content);
        } else if line.starts_with('\\') && text.ends_with('\n') {
            text.pop();
        }
    }
    text
}
