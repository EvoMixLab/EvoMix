use agent_client_protocol::{Error as AcpError, ErrorCode};
use serde_json::{Map, Value, json};

use crate::acp::driver::{DriverError, DriverErrorKind};

/// ACP custom implementation-specific codes outside reserved ranges `-32768..=-32000` and `-32899..=-32800`.
pub const MODEL_FAILURE_CODE: i32 = -31000;
pub const RATE_LIMIT_CODE: i32 = -31001;
pub const CONCURRENT_PROMPT_CODE: i32 = -31002;

/// The `kind` of an error or a notice that says that Claude Code has ended.
pub(crate) const AGENT_ENDED: &str = "agent_ended";

pub fn invalid_request(message: &str) -> AcpError {
    AcpError::new(ErrorCode::INVALID_REQUEST, message)
}

pub fn method_not_found() -> AcpError {
    AcpError::method_not_found()
}

pub fn invalid_params(message: &str) -> AcpError {
    AcpError::new(ErrorCode::INVALID_PARAMS, message)
}

pub fn session_not_found(session_id: &str) -> AcpError {
    AcpError::new(ErrorCode::RESOURCE_NOT_FOUND, "Session not found")
        .data(Some(json!({"sessionId": session_id})))
}

pub fn session_already_open(session_id: &str) -> AcpError {
    AcpError::new(
        ErrorCode::INVALID_REQUEST,
        "This session is already open. Send prompts to it, or close it before loading it again.",
    )
    .data(Some(json!({"sessionId": session_id})))
}

/// The id stays held while the driver may still run, so a start is refused until a close answers.
pub fn session_still_closing(session_id: &str) -> AcpError {
    AcpError::new(
        ErrorCode::INVALID_REQUEST,
        "This session has not finished closing. Send session/close for it, then open it again.",
    )
    .data(Some(json!({"sessionId": session_id})))
}

/// The session has ended, so no prompt reaches the driver; `session/load` or `session/resume` goes on with the conversation.
pub(crate) fn agent_ended(session_id: &str, detail: &str) -> AcpError {
    AcpError::new(
        ErrorCode::RESOURCE_NOT_FOUND,
        "Claude Code has ended, so this session takes no more prompts. session/load or session/resume goes on with the conversation.",
    )
    .data(Some(json!({
        "sessionId": session_id,
        "kind": AGENT_ENDED,
        "detail": redact_hook_urls(detail),
    })))
}

pub fn too_many_sessions(limit: usize) -> AcpError {
    AcpError::new(
        ErrorCode::INVALID_REQUEST,
        format!(
            "This connection already has {limit} open or starting sessions. Close one before opening another."
        ),
    )
}

pub fn concurrent_prompt(session_id: &str) -> AcpError {
    AcpError::new(
        ErrorCode::new(CONCURRENT_PROMPT_CODE),
        "A prompt is already running on this session",
    )
    .data(Some(json!({"sessionId": session_id})))
}

/// A refused hook event never reached the session, so its prompts fail with the reason instead of running on partial state.
pub(crate) fn hook_fault(reason: &str, session_id: &str) -> AcpError {
    AcpError::new(ErrorCode::INTERNAL_ERROR, hook_fault_text(reason)).data(Some(json!({
        "kind": "hook_fault",
        "sessionId": session_id,
        "detail": redact_hook_urls(reason),
    })))
}

/// The sentence that tells the client what a lost hook event means, with the reason in it.
pub(crate) fn hook_fault_text(reason: &str) -> String {
    redact_hook_urls(&format!(
        "EvoMix lost an event from Claude Code ({reason}), so it no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record."
    ))
}

/// The session is closed in EvoMix even when this error is returned, so a repeated close answers success.
pub(crate) fn close_failed(error: &DriverError) -> AcpError {
    AcpError::new(
        ErrorCode::new(MODEL_FAILURE_CODE),
        non_empty_message(&error.message, "Closing the session failed"),
    )
    .data(Some(model_data("close_failed", error)))
}

fn first_non_empty(values: [&str; 2]) -> String {
    let raw = values
        .into_iter()
        .find(|value| !value.trim().is_empty())
        .unwrap_or("Model request failed");
    redact_hook_urls(raw)
}

/// Strips `/hook/<token>` URL segments from error strings so hook tokens never reach clients or logs.
pub(crate) fn redact_hook_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("/hook/") {
        let before = &rest[..pos];
        // Include a preceding loopback base URL (`http://127.0.0.1:<port>`) if directly attached.
        let cut = if let Some(host_pos) = before.rfind("http://127.0.0.1:") {
            let host_tail = &before[host_pos + "http://127.0.0.1:".len()..];
            if host_tail
                .chars()
                .all(|character| character.is_ascii_digit())
                && !host_tail.is_empty()
            {
                host_pos
            } else {
                pos
            }
        } else {
            pos
        };
        out.push_str(&before[..cut]);
        let after_marker = &rest[pos + "/hook/".len()..];
        let next_slash = after_marker.find('/').unwrap_or(after_marker.len());
        // Skip token segment and also omit the event path segment if it looks like a hook event name.
        let after_token = &after_marker[next_slash..];
        out.push_str("[redacted-hook-endpoint]");
        let skip_event = if let Some(tail) = after_token.strip_prefix('/') {
            let seg_end = tail
                .find(|character: char| !character.is_ascii_alphabetic())
                .unwrap_or(tail.len());
            if seg_end > 0 { 1 + seg_end } else { 0 }
        } else {
            0
        };
        rest = &after_token[skip_event..];
    }
    out.push_str(rest);
    out
}

/// What a driver says about the end of Claude Code, when its prompt has ended with this error.
pub(crate) fn agent_end_detail(error: &DriverError) -> Option<String> {
    let is_end = error.hook_kind.as_deref() == Some(AGENT_ENDED);
    is_end.then(|| first_non_empty([&error.detail, &error.message]))
}

fn model_data(kind: &str, error: &DriverError) -> Value {
    let mut data = Map::new();
    data.insert("kind".to_owned(), Value::String(kind.to_owned()));
    data.insert(
        "detail".to_owned(),
        Value::String(first_non_empty([&error.detail, &error.message])),
    );
    Value::Object(data)
}

fn kind_label(error: &DriverError, default: &str) -> String {
    error
        .hook_kind
        .as_deref()
        .filter(|label| !label.trim().is_empty())
        .unwrap_or(default)
        .to_owned()
}

/// Maps a non-cancel driver failure onto its JSON-RPC error (`error` objects never carry `_meta`).
pub fn from_driver_error(error: &DriverError, session_id: &str) -> AcpError {
    match error.kind {
        DriverErrorKind::SessionNotFound => {
            let base = non_empty_message(&error.message, "Session not found");
            let message = if error.detail.trim().is_empty() {
                base
            } else {
                redact_hook_urls(&format!("{base}: {}", error.detail.trim()))
            };
            AcpError::new(ErrorCode::RESOURCE_NOT_FOUND, message)
                .data(Some(json!({"sessionId": session_id})))
        }
        DriverErrorKind::RateLimit => AcpError::new(
            ErrorCode::new(RATE_LIMIT_CODE),
            non_empty_message(&error.message, "Model API error: rate_limit"),
        )
        .data(Some(model_data(&kind_label(error, "rate_limit"), error))),
        DriverErrorKind::Authentication => AcpError::new(
            ErrorCode::AUTH_REQUIRED,
            "Authentication failed. Run `claude` in this folder, sign in, then send the message again.",
        )
        .data(Some(model_data("authentication_failed", error))),
        DriverErrorKind::General => AcpError::new(
            ErrorCode::new(MODEL_FAILURE_CODE),
            non_empty_message(&error.message, "Model API error"),
        )
        .data(Some(model_data(&kind_label(error, "model_error"), error))),
        DriverErrorKind::Cancelled => AcpError::new(
            ErrorCode::REQUEST_CANCELLED,
            non_empty_message(&error.message, "Request cancelled"),
        ),
        DriverErrorKind::InvalidParams => {
            invalid_params(&non_empty_message(&error.message, "Invalid params"))
        }
    }
}

fn non_empty_message(message: &str, fallback: &str) -> String {
    if message.trim().is_empty() {
        fallback.to_owned()
    } else {
        redact_hook_urls(message)
    }
}
