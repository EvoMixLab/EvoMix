//! What an MCP server of Claude Code asks a person: a form, or a page to open. While the hook waits, the terminal
//! shows nothing. Claude Code opens no page after a yes from a hook, so the client has to do that.

use std::sync::Arc;

use evomix_protocol::Why;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::form::{FormAnswer, read_answer};
use super::{FlowInner, SharedTicket, TicketGuard, lock};
use crate::acp::permission_race::{RaceResult, race_request};
use crate::acp::token;

#[derive(Deserialize)]
pub(crate) struct ElicitationHook {
    mcp_server_name: String,
    message: String,
    /// A form if there is none.
    mode: Option<String>,
    requested_schema: Option<Value>,
    url: Option<String>,
    elicitation_id: Option<String>,
}

/// An empty reply leaves the question to the terminal.
pub(crate) async fn run_elicitation(flow: &Arc<FlowInner>, hook: ElicitationHook) -> Value {
    let is_page = hook.mode.as_deref() == Some("url");
    let calls_end = flow.tools.watch_server_calls(&hook.mcp_server_name);
    let Some(params) = params_of(flow, hook) else {
        return json!({});
    };
    let mut guard = TicketGuard::new(flow, Arc::new(SharedTicket::new()));
    // Nobody can answer this in the terminal.
    guard.gone = Why::Over;
    let answer = ask(flow, params, &guard, calls_end).await;
    guard.finished = true;
    let (action, content) = match answer {
        Some(FormAnswer::Accept(_)) if is_page => ("accept", None),
        Some(FormAnswer::Accept(content)) => ("accept", Some(content)),
        Some(FormAnswer::Decline(_)) => ("decline", None),
        Some(FormAnswer::Cancel(_)) | None => ("cancel", None),
    };
    reply(action, content)
}

/// The parameters of `elicitation/create`. `None` if the client cannot show this.
fn params_of(flow: &FlowInner, hook: ElicitationHook) -> Option<Value> {
    let forms = flow.config.forms;
    let mut params = json!({
        "sessionId": flow.config.session_id,
        "message": hook.message,
        "_meta": {"evomix/mcpServer": {"name": hook.mcp_server_name}},
    });
    match hook.mode.as_deref() {
        None | Some("form") if forms.fields => {
            params["mode"] = json!("form");
            params["requestedSchema"] = hook.requested_schema?;
        }
        Some("url") if forms.pages => {
            params["mode"] = json!("url");
            params["url"] = json!(hook.url?);
            let id = hook.elicitation_id.or_else(|| token::random_hex().ok());
            params["elicitationId"] = json!(id?);
        }
        _ => return None,
    }
    Some(params)
}

/// `None` if nobody has answered.
async fn ask(
    flow: &FlowInner,
    params: Value,
    guard: &TicketGuard,
    calls_end: Option<oneshot::Receiver<Why>>,
) -> Option<FormAnswer> {
    let (_never, never_ends) = oneshot::channel();
    let mut ended = calls_end.unwrap_or(never_ends);
    let mut cancel_rx = flow.cancel_epoch.subscribe();
    // What was sent before the form has to arrive before it. A cancelled turn can end meanwhile.
    flow.tools.flush().await.ok()?;
    if flow.is_over() || cancel_rx.has_changed().unwrap_or(true) {
        return None;
    }
    let mut handle = flow.channel.send_form(params);
    *lock(&guard.shared.acp_request_id) = Some(handle.request_id.clone());
    let why = match race_request(
        flow.config.approval_expiry,
        &mut handle.response,
        &mut cancel_rx,
        &mut ended,
    )
    .await
    {
        RaceResult::Response(result) => return read_answer(result).ok(),
        RaceResult::Expired => Why::Expired,
        RaceResult::Ended(why) => why,
        RaceResult::Cancelled => Why::Over,
    };
    guard.shared.cancel_outstanding(&*flow.channel, why);
    None
}

fn reply(action: &str, content: Option<Map<String, Value>>) -> Value {
    let mut output = json!({"hookEventName": "Elicitation", "action": action});
    if let Some(content) = content {
        output["content"] = Value::Object(content);
    }
    json!({ "hookSpecificOutput": output })
}
