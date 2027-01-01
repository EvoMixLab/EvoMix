//! A tool of an MCP server that Codex wants to use.

use evomix_protocol::{Action, Grant};
use serde_json::{Value, json};

use super::approval::{Wanted, approval, others};
use crate::codex::calls::Calls;
use crate::fields::{Fields, Unclear};

pub fn read(mut fields: Fields, thread: &str, calls: &Calls) -> Result<Wanted, Unclear> {
    let server: String = fields.need("serverName")?;
    let reason = fields.take("message")?;
    fields.leave_out(&["mode", "requestedSchema"]);
    let mut tool: Fields = fields.need("_meta")?;
    tool.leave_out(&["codex_approval_kind"]);
    if is_repeated(tool.get("tool_params_display"), tool.get("tool_params")) {
        tool.leave_out(&["tool_params_display"]);
    }
    let name: Option<String> = tool.take("tool_name")?;
    let name = name.filter(|name| !name.is_empty());
    let about = tool.take("tool_description")?;
    let lasts: Option<Value> = tool.take("persist")?;
    let input = tool.get("tool_params");
    // Codex does not say which call waits, and older versions do not name the tool either.
    let running = calls.of_tool(thread, &server, name.as_deref(), input);
    let call = running.first().filter(|_| running.len() == 1);
    let said = |field: &str| call?[field].as_str().map(ToOwned::to_owned);
    let item = said("id");
    let name = name.or_else(|| said("tool"));
    let name = name.ok_or_else(|| Unclear::missing("tool_name"))?;
    let input: Option<Fields> = tool.take("tool_params")?;
    let action = Action::Tool {
        server: Some(server),
        name,
        about,
        input: input.unwrap_or_default().all(),
    };
    // Codex itself writes no null here, but a server can.
    let mut details = tool.all();
    details.extend(others(fields));
    // If no call waits, only the server has asked, and Codex remembers nothing.
    let is_offered = !running.is_empty() && lasts.is_some_and(|lasts| has_session(&lasts));
    Ok(Wanted {
        item,
        reason,
        approval: approval(action, details, is_offered.then_some(Grant::SameTool)),
    })
}

/// Codex writes the input a second time for its own terminal. Only if nothing differs, nobody has to see
/// this.
fn is_repeated(display: &Value, input: &Value) -> bool {
    let is_same = |entry: &Value| {
        let name = entry["name"].as_str().unwrap_or_default();
        let value = input.get(name);
        value.is_some_and(|value| {
            *entry == json!({ "name": name, "value": value, "display_name": name })
        })
    };
    let entries = display.as_array();
    entries.is_some_and(|entries| entries.iter().all(is_same))
}

/// Codex writes one word, or a list of them.
fn has_session(lasts: &Value) -> bool {
    let words = lasts
        .as_array()
        .map_or(std::slice::from_ref(lasts), Vec::as_slice);
    words.iter().any(|word| word == "session")
}
