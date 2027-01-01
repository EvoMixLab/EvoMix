//! What Claude Code asks EvoMix. Nobody can be asked yet, so every question is declined or stopped,
//! and Claude Code is answered at once.

use agent_client_protocol::v1::schema::{
    Meta, PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome, ToolKind,
};
use serde_json::{Value, json};

use super::failures;
use super::message;
use crate::{Event, Step};

const REASON_KEY: &str = "evomix/reason";
const DECLINED: &str = "EvoMix cannot ask the person yet, so it declined this.";
const TERMINAL_KEY: &str = "evomix/terminalQuestion";
const TERMINAL_QUESTION: &str = "Claude Code asks something in its terminal, and EvoMix cannot show it yet.\n\
    Answer it in the terminal.";

/// Answers a request of Claude Code. A permission is declined, and a question of the terminal is
/// stopped, so that the turn ends and nothing waits for ever.
pub fn answer(id: &Value, method: &str, params: &Value) -> Step {
    if method == "session/request_permission" {
        return permission(id, params);
    }
    let line = message::refusal(id, -32601, "EvoMix cannot answer this yet");
    let reason = format!("Claude Code asked for {method}, which EvoMix cannot answer yet.");
    Step {
        lines: vec![line],
        events: vec![Event::Failed(reason)],
        ..Step::default()
    }
}

fn permission(id: &Value, params: &Value) -> Step {
    let request: RequestPermissionRequest = match serde_json::from_value(params.clone()) {
        Ok(request) => request,
        Err(error) => {
            let reason = failures::unreadable_request(&error.to_string());
            return cancelled(id, reason);
        }
    };
    if is_terminal_question(&request) {
        let outcome = selected("stop".into());
        return Step {
            lines: vec![respond(id, outcome, None)],
            events: vec![Event::Failed(TERMINAL_QUESTION.to_owned())],
            ..Step::default()
        };
    }
    let (outcome, meta) = decline(&request.options);
    Step {
        lines: vec![respond(id, outcome, meta)],
        events: vec![Event::Failed(asked(&request))],
        ..Step::default()
    }
}

fn is_terminal_question(request: &RequestPermissionRequest) -> bool {
    let meta = request.meta.as_ref();
    meta.is_some_and(|meta| meta.get(TERMINAL_KEY) == Some(&Value::Bool(true)))
}

/// The reason option, else the first option that rejects, else nothing: the question is cancelled.
fn decline(options: &[PermissionOption]) -> (RequestPermissionOutcome, Option<Meta>) {
    let with_reason = options
        .iter()
        .find(|option| option.option_id.0.as_ref() == "reject-with-reason");
    if let Some(option) = with_reason {
        let reason = Meta::from_iter([(REASON_KEY.to_owned(), json!(DECLINED))]);
        return (selected(option.option_id.clone()), Some(reason));
    }
    let reject = options
        .iter()
        .find(|option| option.kind == PermissionOptionKind::RejectOnce);
    match reject {
        Some(option) => (selected(option.option_id.clone()), None),
        None => (RequestPermissionOutcome::Cancelled, None),
    }
}

fn selected(option_id: PermissionOptionId) -> RequestPermissionOutcome {
    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option_id))
}

/// What Claude Code wanted to do, in words that a person understands.
fn asked(request: &RequestPermissionRequest) -> String {
    let verb = match request.tool_call.fields.kind {
        Some(ToolKind::Read) => "read",
        Some(ToolKind::Edit) => "change",
        Some(ToolKind::Delete) => "delete",
        Some(ToolKind::Move) => "move",
        Some(ToolKind::Search) => "search",
        Some(ToolKind::Execute) => "run",
        Some(ToolKind::Fetch) => "fetch",
        _ => "use",
    };
    let title = request
        .tool_call
        .fields
        .title
        .as_deref()
        .unwrap_or("a tool");
    format!(
        "Claude Code asked to {verb} {title}, which needs your approval. \
         EvoMix cannot ask you yet, so it declined."
    )
}

fn cancelled(id: &Value, reason: String) -> Step {
    Step {
        lines: vec![respond(id, RequestPermissionOutcome::Cancelled, None)],
        events: vec![Event::Failed(reason)],
        ..Step::default()
    }
}

fn respond(id: &Value, outcome: RequestPermissionOutcome, meta: Option<Meta>) -> String {
    let response = RequestPermissionResponse::new(outcome).meta(meta);
    match message::encode(&response) {
        Ok(result) => message::answer(id, &result),
        Err(reason) => message::refusal(id, -32603, &reason),
    }
}
