use agent_client_protocol::{Error as AcpError, ErrorCode};
use serde_json::{Map, Value, json};

use crate::acp::driver::{DriverError, DriverErrorKind};

/// ACP custom implementation-specific codes outside reserved ranges `-32768..=-32000` and `-32899..=-32800`.
pub const MODEL_FAILURE_CODE: i32 = -31000;
pub const RATE_LIMIT_CODE: i32 = -31001;
pub const CONCURRENT_PROMPT_CODE: i32 = -31002;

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
    AcpError::new(
        ErrorCode::INTERNAL_ERROR,
        redact_hook_urls(&format!(
            "EvoMix lost an event from Claude Code ({reason}), so it no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record."
        )),
    )
    .data(Some(json!({
        "kind": "hook_fault",
        "detail": redact_hook_urls(reason),
        "sessionId": session_id,
    })))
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
        DriverErrorKind::General if error.hook_kind.as_deref() == Some("hook_fault") => {
            // A lost event of Claude Code ends a prompt with an internal error, as a refused hook does.
            AcpError::new(
                ErrorCode::INTERNAL_ERROR,
                non_empty_message(&error.message, "EvoMix lost an event from Claude Code"),
            )
            .data(Some(json!({
                "kind": "hook_fault",
                "detail": redact_hook_urls(&error.detail),
                "sessionId": session_id,
            })))
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_hook_event_ends_a_prompt_with_internal_error_and_its_detail()
    -> Result<(), serde_json::Error> {
        let error = DriverError {
            kind: DriverErrorKind::General,
            message: "EvoMix lost an event from Claude Code (PreToolUse hook refused: body is not a JSON object), so it no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record.".to_owned(),
            detail: "PreToolUse hook refused: body is not a JSON object".to_owned(),
            hook_kind: Some("hook_fault".to_owned()),
        };

        let mapped = serde_json::to_value(from_driver_error(&error, "session-1"))?;

        assert_eq!(mapped["code"], json!(-32603), "{mapped}");
        assert_eq!(
            mapped["data"],
            json!({
                "kind": "hook_fault",
                "detail": "PreToolUse hook refused: body is not a JSON object",
                "sessionId": "session-1",
            }),
            "{mapped}"
        );
        let message = mapped["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("PreToolUse hook refused") && message.contains("open it again"),
            "{mapped}"
        );
        Ok(())
    }
}
