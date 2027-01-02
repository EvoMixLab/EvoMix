use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Json;
use axum::extract::{Path as AxumPath, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::acp::hook_ingress::{
    QueuedAction, enqueue_non_permission, hook_status_body, is_subagent_content,
    parse_non_permission_event,
};
use crate::acp::hook_types::{HookEventSender, PermissionRequestHook};
use crate::acp::permission_flow::elicitation::run_elicitation;
use crate::acp::permission_flow::{CLOSED_DENY_MESSAGE, FlowInner, run_permission};
use crate::acp::permissions::{
    INVALID_REQUEST_MESSAGE, PERMISSION_UNREADABLE_MESSAGE, deny_decision, permission_hook_reply,
};
use crate::acp::settings::HOOK_EVENTS;
use crate::acp::tools::ToolHandle;

const MAX_HOOK_BODY_BYTES: usize = 32 * 1024 * 1024;

pub(crate) struct RouteState {
    pub(crate) token: String,
    pub(crate) tools: ToolHandle,
    pub(crate) closed: Arc<AtomicBool>,
    pub(crate) flow: Arc<FlowInner>,
    pub(crate) hook_events: HookEventSender,
    pub(crate) tool_actions: mpsc::Sender<QueuedAction>,
}

fn token_matches(expected: &str, provided: &str) -> bool {
    if expected.len() != provided.len() {
        return false;
    }
    let diff = expected
        .bytes()
        .zip(provided.bytes())
        .fold(0_u8, |acc, (left, right)| acc | (left ^ right));
    diff == 0
}

pub(crate) async fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Parses a PermissionRequest that can be answered, since a missing tool name or input would reach the client as null.
fn parse_permission_hook(body: &[u8]) -> Option<PermissionRequestHook> {
    match serde_json::from_slice::<PermissionRequestHook>(body) {
        Ok(hook) if !hook.tool_name.is_empty() && hook.tool_input.is_object() => Some(hook),
        Ok(_) => {
            tracing::warn!("rejected a PermissionRequest without a tool name or an input object");
            None
        }
        Err(error) => {
            // Only the error class is logged, because serde messages can quote the body.
            tracing::warn!(category = ?error.classify(), "rejected an unparseable PermissionRequest");
            None
        }
    }
}

pub(crate) async fn hook_endpoint(
    State(state): State<Arc<RouteState>>,
    AxumPath((token, event)): AxumPath<(String, String)>,
    request: Request,
) -> Response {
    // Checked before the body is read, so a wrong token cannot make the server buffer a large body.
    if !token_matches(&state.token, &token) || !HOOK_EVENTS.contains(&event.as_str()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = match axum::body::to_bytes(request.into_body(), MAX_HOOK_BODY_BYTES).await {
        Ok(body) => body,
        Err(error) => {
            tracing::warn!(hook = %event, %error, "hook body was refused");
            return refused_body_reply(&state, &event).await;
        }
    };
    match event.as_str() {
        "PermissionRequest" => permission_reply(&state, &body).await,
        "Elicitation" => elicitation_reply(&state, &body).await,
        _ => non_permission_reply(&state, &event, &body),
    }
}

/// A PermissionRequest that cannot be answered is denied with its reason and shown as a failed tool call,
/// because a bare error status reaches the user only as a failed hook.
async fn refuse_permission(state: &RouteState, reason: &str) -> Response {
    if let Err(error) = state.tools.announce_refused_permission(reason).await {
        state.hook_events.report_fault(format!(
            "PermissionRequest could not be shown as a refused tool call: {error}"
        ));
    }
    let reply = permission_hook_reply(deny_decision(reason, false));
    (StatusCode::OK, Json(reply)).into_response()
}

/// A refused hook body is never delivered, so the session records a fault that names the event.
fn refuse_hook_body(state: &RouteState, event: &str, reason: &str, status: StatusCode) -> Response {
    state
        .hook_events
        .report_fault(format!("{event} hook refused: {reason}"));
    (status, Json(json!({}))).into_response()
}

async fn refused_body_reply(state: &RouteState, event: &str) -> Response {
    match event {
        "PermissionRequest" => refuse_permission(state, PERMISSION_UNREADABLE_MESSAGE).await,
        "Elicitation" => left_to_the_terminal(),
        _ => refuse_hook_body(
            state,
            event,
            "body could not be read in full",
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    }
}

async fn permission_reply(state: &RouteState, body: &[u8]) -> Response {
    if state.closed.load(Ordering::SeqCst) {
        let reply = permission_hook_reply(deny_decision(CLOSED_DENY_MESSAGE, false));
        return (StatusCode::OK, Json(reply)).into_response();
    }
    let Some(hook) = parse_permission_hook(body) else {
        return refuse_permission(state, INVALID_REQUEST_MESSAGE).await;
    };
    let reply = run_permission(state.flow.clone(), hook).await;
    (StatusCode::OK, Json(reply)).into_response()
}

async fn elicitation_reply(state: &RouteState, body: &[u8]) -> Response {
    match serde_json::from_slice(body) {
        Ok(hook) => Json(run_elicitation(&state.flow, hook).await).into_response(),
        Err(error) => {
            // Only the error class is logged, because serde messages can quote the body.
            tracing::warn!(category = ?error.classify(), "could not read a form of an MCP server");
            left_to_the_terminal()
        }
    }
}

/// Somebody can still answer there, and the conversation has lost nothing. So this is no fault of the session.
fn left_to_the_terminal() -> Response {
    Json(json!({})).into_response()
}

fn non_permission_reply(state: &RouteState, event: &str, body: &[u8]) -> Response {
    if state.closed.load(Ordering::SeqCst) {
        return (StatusCode::OK, Json(json!({}))).into_response();
    }
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return refuse_hook_body(state, event, "body is not JSON", StatusCode::BAD_REQUEST);
    };
    if !value.is_object() {
        return refuse_hook_body(
            state,
            event,
            "body is not a JSON object",
            StatusCode::BAD_REQUEST,
        );
    }
    track_subagent_calls(&state.tools, event, &value);
    state.tools.follow_server_calls(event, &value);
    if is_subagent_content(event, &value) {
        // Subagent calls are never shown; only their ids are kept, so their permission requests can pair with them.
        tracing::debug!(hook = %event, "subagent hook kept out of the session stream");
        return (StatusCode::OK, Json(json!({}))).into_response();
    }
    state.flow.work_folder.follow(event, &value);
    // Only the event name is logged: the body can hold conversation text.
    let Some(hook_event) = parse_non_permission_event(event, body) else {
        return refuse_hook_body(
            state,
            event,
            "body does not match its event schema",
            StatusCode::BAD_REQUEST,
        );
    };
    let delivered = enqueue_non_permission(
        &state.hook_events,
        &state.tool_actions,
        &state.tools,
        hook_event,
        body.len(),
    );
    let (status, body) = hook_status_body(delivered);
    (status, body).into_response()
}

/// Keeps only the ids of subagent calls, so a subagent's permission request can pair with its own call.
fn track_subagent_calls(tools: &ToolHandle, event: &str, value: &Value) {
    let agent_id = text_field(value, "agent_id");
    if agent_id.is_empty() {
        return;
    }
    let tool_use_id = text_field(value, "tool_use_id");
    match event {
        "PreToolUse" => {
            let input = value.get("tool_input").cloned().unwrap_or(Value::Null);
            let tool_name = text_field(value, "tool_name");
            tools.record_subagent_pre_tool(agent_id, tool_name, &input, tool_use_id);
        }
        "PostToolUse" | "PostToolUseFailure" | "PermissionDenied" => {
            tools.end_subagent_call(agent_id, tool_use_id, value.get("tool_response"))
        }
        "SubagentStop" => tools.forget_subagent(agent_id),
        _ => {}
    }
}

fn text_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}
