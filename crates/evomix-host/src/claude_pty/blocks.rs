//! The blocks of a message: what each type becomes, and what a block without a needed field does.

use std::collections::HashSet;

use serde_json::{Map, Value};

use super::jsonl::RawBlock;
use super::pasted::unwrap_pasted;
use super::transcript::{Block, ToolResult, ToolUse};
use super::unreadable::Unreadable;

/// The calls and results that the line being read shows: the transcript keeps them only when the
/// whole line is read, so a line that fails later does not hide them from the next one.
#[derive(Default)]
pub(super) struct Row {
    pub(super) tools: HashSet<String>,
    pub(super) results: HashSet<String>,
}

/// What one block of an assistant line becomes, unless it was shown already.
pub(super) fn assistant_block(
    raw: RawBlock,
    seen_tools: &HashSet<String>,
    seen_results: &HashSet<String>,
    row: &mut Row,
) -> Result<Option<Block>, Unreadable> {
    let RawBlock { kind, mut fields } = raw;
    let block = match kind.as_str() {
        "text" => {
            let text = string_field(&mut fields, &kind, "text")?;
            (!text.is_empty()).then_some(Block::Text(text))
        }
        "thinking" => {
            let thinking = string_field(&mut fields, &kind, "thinking")?;
            (!thinking.is_empty()).then_some(Block::Thinking(thinking))
        }
        "tool_use" | "server_tool_use" | "mcp_tool_use" => {
            let id = string_field(&mut fields, &kind, "id")?;
            let name = string_field(&mut fields, &kind, "name")?;
            let input = input_field(&mut fields, &kind)?;
            // A call written again under another line is shown once.
            if seen_tools.contains(&id) || !row.tools.insert(id.clone()) {
                None
            } else {
                Some(Block::ToolUse(ToolUse { id, name, input }))
            }
        }
        // The content of a redacted thought is encrypted and cannot be shown.
        "redacted_thinking" => None,
        _ if is_tool_result(&kind) => result(fields, seen_results, row)?.map(Block::ToolResult),
        _ => Some(Block::Other(kind.clone())),
    };
    Ok(block)
}

/// What the blocks of a user line hold: the text the person wrote or a placeholder for a block
/// that has none, and the results of tool calls.
pub(super) fn user_blocks(
    blocks: Vec<RawBlock>,
    person: bool,
    seen_results: &HashSet<String>,
    row: &mut Row,
) -> Result<(Vec<String>, Vec<ToolResult>), Unreadable> {
    let mut texts = Vec::new();
    let mut results = Vec::new();
    for raw in blocks {
        let RawBlock { kind, mut fields } = raw;
        if kind == "text" {
            let text = unwrap_pasted(&string_field(&mut fields, &kind, "text")?);
            if person && !text.is_empty() {
                texts.push(text);
            }
        } else if is_tool_result(&kind) {
            if let Some(result) = result(fields, seen_results, row)? {
                results.push(result);
            }
        } else if person && kind != "redacted_thinking" {
            texts.push(format!("[{kind}]"));
        }
    }
    Ok((texts, results))
}

fn result(
    mut fields: Map<String, Value>,
    seen_results: &HashSet<String>,
    row: &mut Row,
) -> Result<Option<ToolResult>, Unreadable> {
    let tool_use_id = string_field(&mut fields, "tool_result", "tool_use_id")?;
    let is_error = match fields.remove("is_error") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => flag,
        Some(_) => {
            return Err(unreadable(
                "a `tool_result` block has an `is_error` that is not a boolean".to_owned(),
            ));
        }
    };
    let text = result_text(fields.remove("content"))?;
    // A result written again under another line is shown once.
    if seen_results.contains(&tool_use_id) || !row.results.insert(tool_use_id.clone()) {
        return Ok(None);
    }
    Ok(Some(ToolResult {
        tool_use_id,
        is_error,
        text,
    }))
}

fn is_tool_result(kind: &str) -> bool {
    kind == "tool_result" || kind.ends_with("_tool_result")
}

fn unreadable(what: String) -> Unreadable {
    Unreadable {
        message: format!("EvoMix cannot read a line from Claude Code: {what}"),
    }
}

fn string_field(
    fields: &mut Map<String, Value>,
    kind: &str,
    name: &str,
) -> Result<String, Unreadable> {
    match fields.remove(name) {
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(unreadable(format!(
            "a `{kind}` block has a `{name}` that is not text"
        ))),
        None => Err(unreadable(format!("a `{kind}` block has no `{name}`"))),
    }
}

fn input_field(fields: &mut Map<String, Value>, kind: &str) -> Result<Value, Unreadable> {
    match fields.remove("input") {
        Some(input @ Value::Object(_)) => Ok(input),
        Some(_) => Err(unreadable(format!(
            "a `{kind}` block has an `input` that is not an object"
        ))),
        None => Err(unreadable(format!("a `{kind}` block has no `input`"))),
    }
}

fn result_text(content: Option<Value>) -> Result<String, Unreadable> {
    match content {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(text),
        Some(Value::Object(part)) => part_text(&Value::Object(part)),
        Some(Value::Array(parts)) => {
            let mut texts = Vec::with_capacity(parts.len());
            for part in &parts {
                texts.push(part_text(part)?);
            }
            Ok(texts.join("\n"))
        }
        Some(_) => Err(unreadable(
            "a `tool_result` block has a `content` of another shape".to_owned(),
        )),
    }
}

fn part_text(part: &Value) -> Result<String, Unreadable> {
    let Some(part) = part.as_object() else {
        return Err(unreadable("a part that is not an object".to_owned()));
    };
    let Some(part_kind) = part.get("type").and_then(Value::as_str) else {
        return Err(unreadable("a part with no `type`".to_owned()));
    };
    match part_kind {
        "text" => string_part(part, "text", "text"),
        "tool_reference" => string_part(part, "tool_reference", "tool_name"),
        _ => Ok(format!("[{part_kind}]")),
    }
}

fn string_part(
    part: &Map<String, Value>,
    part_kind: &str,
    field: &str,
) -> Result<String, Unreadable> {
    part.get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| unreadable(format!("a `{part_kind}` part has no `{field}`")))
}
