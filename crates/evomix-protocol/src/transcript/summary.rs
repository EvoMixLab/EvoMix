use std::borrow::Cow;

use serde_json::Value;

/// What says most about a tool call, the best first.
const TELLING: [&str; 8] = [
    "command",
    "file_path",
    "path",
    "pattern",
    "query",
    "url",
    "prompt",
    "description",
];

const LONGEST: usize = 200;

/// One line about the input of a tool, which is a text or a JSON object.
pub fn summary(input: &str) -> String {
    let object = serde_json::from_str(input).ok().filter(Value::is_object);
    let text = match &object {
        Some(object) => TELLING
            .iter()
            .filter_map(|key| object[key].as_str())
            .find(|text| !text.trim().is_empty())
            .map_or_else(|| Cow::Owned(object.to_string()), Cow::Borrowed),
        None => Cow::Borrowed(input),
    };
    first_line(&text)
}

/// The first line that says something, cut to a length that fits into a row.
pub fn first_line(text: &str) -> String {
    let mut lines = text.lines().map(str::trim);
    let line = lines.find(|line| !line.is_empty()).unwrap_or_default();
    line.chars().take(LONGEST).collect()
}
