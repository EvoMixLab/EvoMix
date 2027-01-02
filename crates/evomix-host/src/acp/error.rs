use agent_client_protocol::{Error as AcpError, ErrorCode};
use serde_json::{Value, json};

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

const SCHEMA_MISMATCH: &str = "the value does not match the schema of the method";
/// Serde messages that name a field of the schema or count an array, so they carry nothing of the request.
const VALUE_FREE_PREFIXES: [&str; 3] = ["missing field `", "duplicate field `", "invalid length "];

/// Values of a request can be private and long, so the reason keeps serde's wording without them.
pub(crate) fn describe_decode_error(error: &serde_json::Error) -> String {
    let message = error.to_string();
    for prefix in ["invalid type: ", "invalid value: "] {
        if let Some(rest) = message.strip_prefix(prefix) {
            return kind_and_expected(rest).map_or_else(
                || SCHEMA_MISMATCH.to_owned(),
                |text| format!("{prefix}{text}"),
            );
        }
    }
    for prefix in ["unknown variant", "unknown field"] {
        if let Some(rest) = message.strip_prefix(prefix) {
            return rest.rfind(", expected ").map_or_else(
                || SCHEMA_MISMATCH.to_owned(),
                |index| format!("{prefix}{}", &rest[index..]),
            );
        }
    }
    if VALUE_FREE_PREFIXES
        .iter()
        .any(|prefix| message.starts_with(prefix))
    {
        return message;
    }
    SCHEMA_MISMATCH.to_owned()
}

/// Serde quotes the value it found, so the kind of that value is cut before its first quote.
fn kind_and_expected(rest: &str) -> Option<String> {
    let index = rest.rfind(", expected ")?;
    let (found, wanted) = rest.split_at(index);
    let value_starts = [" `", " \""]
        .into_iter()
        .filter_map(|marker| found.find(marker))
        .min()
        .unwrap_or(found.len());
    Some(format!("{}{wanted}", &found[..value_starts]))
}

/// What a client can do when it names a session that is not open: open one, or load the conversation.
const OPEN_SESSION_ADVICE: &str =
    "Open a session with session/new, or load an existing one with session/load or session/resume.";

pub fn session_not_found(session_id: &str) -> AcpError {
    AcpError::new(
        ErrorCode::RESOURCE_NOT_FOUND,
        format!("Session not found. {OPEN_SESSION_ADVICE}"),
    )
    .data(Some(json!({"sessionId": session_id})))
}

pub fn session_already_open(session_id: &str) -> AcpError {
    AcpError::new(
        ErrorCode::INVALID_REQUEST,
        "This session is already open. Send prompts to it, or close it before loading it again.",
    )
    .data(Some(json!({"sessionId": session_id})))
}

/// The start that holds the id has not answered yet, or it stopped while its program still runs.
pub fn session_still_starting(session_id: &str) -> AcpError {
    AcpError::new(
        ErrorCode::INVALID_REQUEST,
        "This session is still starting. Wait for the answer to the request that started it; if that start failed or was cancelled, try again once its program has ended.",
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
/// When `updates_lost` is set, the answer also says that the last updates were dropped, as the notice of that does.
pub(crate) fn agent_ended(session_id: &str, detail: &str, updates_lost: bool) -> AcpError {
    let said = "Claude Code has ended, so this session takes no more prompts. session/load or session/resume goes on with the conversation.";
    let message = if updates_lost {
        sentence_with_advice(said, &updates_lost_text())
    } else {
        said.to_owned()
    };
    AcpError::new(ErrorCode::RESOURCE_NOT_FOUND, message).data(Some(json!({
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

/// Said after the driver's reason when the client did not take the last updates of a close, which the driver's failure joins.
const LAST_UPDATES_DROPPED: &str =
    "Its last updates were also dropped, because the client did not take them in time.";

/// The kind of a `close_failed` error and of its problem notice.
pub(crate) const CLOSE_FAILED: &str = "close_failed";

/// The kind of an `updates_lost` error and of its problem notice.
pub(crate) const UPDATES_LOST: &str = "updates_lost";

const UPDATES_LOST_SAID: &str = "The session is closed, but its last updates were dropped because the client did not take them in time.";
const UPDATES_LOST_ADVICE: &str = "session/load shows everything that Claude Code has saved.";

/// The session is closed in EvoMix even when this error is returned, so a repeated close answers success.
/// When the last updates were dropped as well, the message and the detail both name it.
pub(crate) fn close_failed(error: &DriverError, updates_lost: bool) -> AcpError {
    let reason = non_empty_message(&error.message, "the driver gave no reason");
    let mut said = format!("Closing the session failed: {reason}");
    if updates_lost {
        said = sentence_with_advice(&said, LAST_UPDATES_DROPPED);
    }
    let message = sentence_with_advice(
        &said,
        "Send session/close again to free its identifier, and check that no Claude Code process of this session is still running before you open it again.",
    );
    AcpError::new(ErrorCode::new(MODEL_FAILURE_CODE), message).data(Some(kind_data(
        CLOSE_FAILED,
        &close_failed_detail(error, updates_lost),
    )))
}

/// The detail of a failed close, which names the lost updates as well when the client did not take them.
pub(crate) fn close_failed_detail(error: &DriverError, updates_lost: bool) -> String {
    let detail = first_non_empty([&error.detail, &error.message]);
    if updates_lost {
        sentence_with_advice(&detail, LAST_UPDATES_DROPPED)
    } else {
        detail
    }
}

/// The session is closed, but the client did not take its last updates in time, so they were dropped.
pub(crate) fn updates_lost() -> AcpError {
    AcpError::new(ErrorCode::new(MODEL_FAILURE_CODE), updates_lost_text())
        .data(Some(kind_data(UPDATES_LOST, UPDATES_LOST_SAID)))
}

/// The same sentence for the error and for the notice that says the last updates were lost.
pub(crate) fn updates_lost_text() -> String {
    sentence_with_advice(UPDATES_LOST_SAID, UPDATES_LOST_ADVICE)
}

/// Joins what happened with what to do, with one full stop between them.
fn sentence_with_advice(said: &str, advice: &str) -> String {
    let said = said.trim_end();
    if said.ends_with('.') {
        format!("{said} {advice}")
    } else {
        format!("{said}. {advice}")
    }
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
    kind_data(kind, &first_non_empty([&error.detail, &error.message]))
}

/// The `data` of an error that the client branches on by its `kind`, with the reason in words.
fn kind_data(kind: &str, detail: &str) -> Value {
    json!({"kind": kind, "detail": detail})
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
    from_driver_error_naming(error, session_id, false)
}

/// As `from_driver_error`; when `updates_lost` is set, the end of Claude Code also says that its last updates were dropped.
pub(crate) fn from_driver_error_naming(
    error: &DriverError,
    session_id: &str,
    updates_lost: bool,
) -> AcpError {
    match error.kind {
        DriverErrorKind::SessionNotFound => {
            let base = non_empty_message(&error.message, "Session not found");
            let message = if error.detail.trim().is_empty() {
                base
            } else {
                redact_hook_urls(&format!("{base}: {}", error.detail.trim()))
            };
            AcpError::new(
                ErrorCode::RESOURCE_NOT_FOUND,
                sentence_with_advice(&message, OPEN_SESSION_ADVICE),
            )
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
            model_failure_message(error, updates_lost),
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

/// The message of a failed prompt. The end of Claude Code also says that its last updates were dropped, when they were.
fn model_failure_message(error: &DriverError, updates_lost: bool) -> String {
    let message = non_empty_message(&error.message, "Model API error");
    if updates_lost && error.hook_kind.as_deref() == Some(AGENT_ENDED) {
        sentence_with_advice(&message, &updates_lost_text())
    } else {
        message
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
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Strict {
        #[serde(rename = "flag")]
        _flag: Option<bool>,
    }

    fn reason(request: Value) -> Option<String> {
        let decoded = serde_json::from_value::<Strict>(request);
        decoded.err().map(|error| describe_decode_error(&error))
    }

    #[test]
    fn a_key_or_a_value_of_the_request_is_never_repeated() {
        let unknown_key = reason(json!({"private-key": true}));
        assert_eq!(
            unknown_key.as_deref(),
            Some("unknown field, expected `flag`")
        );
        let wrong_value = reason(json!({"flag": "private, expected secret"}));
        assert_eq!(
            wrong_value.as_deref(),
            Some("invalid type: string, expected a boolean")
        );
    }

    #[test]
    fn errors_that_name_a_session_or_a_failed_close_say_what_to_do() {
        let missing = session_not_found("session-1");
        assert!(
            missing.message.contains("Session not found"),
            "{}",
            missing.message
        );
        assert!(
            missing.message.contains("session/new"),
            "{}",
            missing.message
        );

        let failed = close_failed(&DriverError::general("claude did not stop in time."), false);
        assert!(
            failed.message.contains("claude did not stop in time."),
            "{}",
            failed.message
        );
        assert!(
            failed.message.contains("session/close again"),
            "{}",
            failed.message
        );
        assert!(
            !failed.message.contains(".."),
            "one full stop: {}",
            failed.message
        );

        let from_driver = from_driver_error(
            &DriverError::session_not_found("Claude Code has no conversation with session ID x."),
            "session-2",
        );
        assert!(
            from_driver.message.contains("no conversation"),
            "{}",
            from_driver.message
        );
        assert!(
            from_driver.message.contains("session/new"),
            "{}",
            from_driver.message
        );
        assert!(
            !from_driver.message.contains(".."),
            "one full stop: {}",
            from_driver.message
        );
    }

    #[test]
    fn a_lost_hook_event_ends_a_prompt_with_internal_error_and_its_detail()
    -> Result<(), serde_json::Error> {
        let error = DriverError::new(
            DriverErrorKind::General,
            "EvoMix lost an event from Claude Code (PreToolUse hook refused: body is not a JSON object), so it no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record.".to_owned(),
            "PreToolUse hook refused: body is not a JSON object".to_owned(),
            Some("hook_fault".to_owned()),
        );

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
