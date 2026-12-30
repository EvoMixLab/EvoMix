use agent_client_protocol::v1::schema::{
    Content, ContentBlock, TextContent, ToolCallContent, ToolCallLocation, ToolKind,
};
use serde_json::Value;

/// Maps a Claude tool name and input to its ACP `ToolKind` and human-readable `title`.
pub fn tool_kind_and_title(tool_name: &str, input: &Value) -> (ToolKind, String) {
    let name_or = |value: Option<String>| value.unwrap_or_else(|| tool_name.to_owned());
    match tool_name {
        "Read" => (ToolKind::Read, name_or(string_field(input, "file_path"))),
        "Write" | "Edit" | "NotebookEdit" => {
            (ToolKind::Edit, name_or(string_field(input, "file_path")))
        }
        "Bash" => (ToolKind::Execute, bash_title(input)),
        "Glob" | "Grep" | "WebSearch" => (
            ToolKind::Search,
            name_or(string_field(input, "pattern").or_else(|| string_field(input, "query"))),
        ),
        "WebFetch" => (ToolKind::Fetch, name_or(string_field(input, "url"))),
        "Task" | "Agent" => (ToolKind::Other, name_or(string_field(input, "description"))),
        _ => (ToolKind::Other, tool_name.to_owned()),
    }
}

fn string_field(input: &Value, field: &str) -> Option<String> {
    input
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn bash_title(input: &Value) -> String {
    if let Some(description) = string_field(input, "description") {
        return description;
    }
    if let Some(command) = input.get("command").and_then(Value::as_str)
        && let Some(first) = command.lines().next().filter(|line| !line.is_empty())
    {
        return first.to_owned();
    }
    "Bash".to_owned()
}

/// Converts a hook `tool_response` value into concise readable text.
pub fn tool_response_text(response: &Value) -> String {
    match response {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

pub(crate) fn text_content_blocks(text: &str) -> Vec<ToolCallContent> {
    vec![ToolCallContent::Content(Content::new(ContentBlock::Text(
        TextContent::new(text),
    )))]
}

pub(crate) fn tool_locations(input: &Value) -> Vec<ToolCallLocation> {
    match string_field(input, "file_path") {
        Some(path) => vec![ToolCallLocation::new(path)],
        None => Vec::new(),
    }
}

/// Caps inline plan text in `toolCall.content` at 64 KiB on a UTF-8 character boundary.
pub(crate) fn truncate_plan(plan: &str) -> &str {
    const MAX_PLAN_BYTES: usize = 64 * 1024;
    if plan.len() <= MAX_PLAN_BYTES {
        return plan;
    }
    let mut end = MAX_PLAN_BYTES;
    while end > 0 && !plan.is_char_boundary(end) {
        end -= 1;
    }
    &plan[..end]
}
