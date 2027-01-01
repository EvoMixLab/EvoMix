use std::future::Future;
use std::sync::Arc;

use agent_client_protocol::v1::schema::{
    CloseSessionRequest, CloseSessionResponse, ContentBlock, LoadSessionRequest, McpServerHttp,
    McpServerSse, McpServerStdio, NewSessionRequest, PromptRequest, PromptResponse,
    ResumeSessionRequest, StopReason,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error as AcpError};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::acp::capabilities::{ClientNotices, initialize_response};
use crate::acp::error::{
    agent_ended, close_failed, concurrent_prompt, describe_decode_error, invalid_params,
    invalid_request, method_not_found, session_not_found, updates_lost,
};
use crate::acp::outbound_budget::OutboundBudget;
use crate::acp::prompt::{PromptJob, spawn_prompt};
use crate::acp::prompt_rules;
use crate::acp::session::ConnectionState;
use crate::acp::session_close::CloseFailure;
use crate::acp::session_entry::SessionEntry;
use crate::acp::session_parts::SessionParts;
use crate::acp::session_setup::{StartAnswer, start_session};
use crate::acp::turn::{
    foreign_resource_host, format_prompt_text, has_empty_resource_path, has_removed_path_character,
    has_unreadable_resource_path,
};

/// Queues the response. Requests are admitted only while the output budget has room, which bounds the responses they make.
pub(crate) fn respond(
    outbound: &OutboundBudget,
    responder: Responder<Value>,
    result: Result<Value, AcpError>,
) {
    if let Err(error) = responder.respond_with_result(result) {
        outbound.close();
        tracing::debug!(%error, "response not sent; the client connection closed");
    }
}

fn respond_error(outbound: &OutboundBudget, responder: Responder<Value>, error: AcpError) {
    respond(outbound, responder, Err(error));
}

fn spawn_json_task<F>(outbound: OutboundBudget, responder: Responder<Value>, task: F)
where
    F: Future<Output = Result<Value, AcpError>> + Send + 'static,
{
    tokio::spawn(async move {
        let result = task.await;
        respond(&outbound, responder, result);
    });
}

/// Answers a start, then opens the queue of its session, so the notices of a new session follow its answer.
fn spawn_session_task<F>(outbound: OutboundBudget, responder: Responder<Value>, task: F)
where
    F: Future<Output = Result<StartAnswer, AcpError>> + Send + 'static,
{
    tokio::spawn(async move {
        match task.await {
            Ok(answer) => {
                respond(&outbound, responder, Ok(answer.response));
                if let Some(ready) = answer.mark_ready {
                    ready.send_replace(true);
                }
                if let Some(release) = answer.release {
                    release.open();
                }
            }
            Err(error) => respond_error(&outbound, responder, error),
        }
    });
}

pub(crate) fn handle_initialize(
    state: &ConnectionState,
    params: &Value,
    responder: Responder<Value>,
) {
    if !params.is_object() && !params.is_null() {
        respond_error(
            &state.outbound,
            responder,
            invalid_params("initialize params must be an object"),
        );
        return;
    }
    state.set_notices(ClientNotices::from_initialize(params));
    let response =
        serde_json::to_value(initialize_response()).map_err(AcpError::into_internal_error);
    respond(&state.outbound, responder, response);
    state
        .initialized
        .store(true, std::sync::atomic::Ordering::SeqCst);
}

fn decode_params<T: DeserializeOwned>(params: &Value, what: &str) -> Result<T, AcpError> {
    serde_json::from_value(params.clone()).map_err(|error| {
        invalid_params(&format!(
            "Invalid {what} parameters: {}",
            describe_decode_error(&error)
        ))
    })
}

/// Crate schema marks `args`/`env` non-default on missing keys although ACP v1 makes them optional.
fn fill_stdio_defaults(params: &Value) -> Value {
    let mut patched = params.clone();
    if let Some(list) = patched.get_mut("mcpServers").and_then(Value::as_array_mut) {
        for item in list.iter_mut() {
            if let Some(obj) = item.as_object_mut() {
                let is_stdio = match obj.get("type") {
                    None => true,
                    Some(Value::String(tag)) => tag == "stdio",
                    _ => false,
                };
                if is_stdio {
                    obj.entry("args".to_owned()).or_insert_with(|| json!([]));
                    obj.entry("env".to_owned()).or_insert_with(|| json!([]));
                }
            }
        }
    }
    patched
}

/// Decodes session parameters, and names the `mcpServers` entry that is wrong by its position.
fn decode_session_params<T: DeserializeOwned>(params: &Value, what: &str) -> Result<T, AcpError> {
    let filled = fill_stdio_defaults(params);
    check_mcp_servers(&filled, what)?;
    decode_params(&filled, what)
}

fn check_mcp_servers(params: &Value, what: &str) -> Result<(), AcpError> {
    let Some(servers) = params.get("mcpServers") else {
        return Ok(());
    };
    // A null list is the empty list, as this server has always taken it.
    if servers.is_null() {
        return Ok(());
    }
    let Some(list) = servers.as_array() else {
        return Err(invalid_params(&format!(
            "Invalid {what} parameters: mcpServers must be a list of servers"
        )));
    };
    for (index, server) in list.iter().enumerate() {
        if let Err(reason) = check_mcp_server(server) {
            return Err(invalid_params(&format!(
                "Invalid {what} parameters: mcpServers[{index}]: {reason}"
            )));
        }
    }
    Ok(())
}

/// Reads an entry as the struct of its transport, because the untagged stdio fallback hides the field that is wrong.
fn check_mcp_server(server: &Value) -> Result<(), String> {
    match server.get("type") {
        None => check_transport::<McpServerStdio>(server),
        Some(Value::String(transport)) => match transport.as_str() {
            "stdio" => check_transport::<McpServerStdio>(server),
            "http" => check_transport::<McpServerHttp>(server),
            "sse" => check_transport::<McpServerSse>(server),
            _ => Err("type: unknown transport, expected stdio, http or sse".to_owned()),
        },
        Some(_) => Err("type: invalid type, expected a text".to_owned()),
    }
}

/// Names the path of the field that is wrong; the root path is left out, because the reason already says what is missing.
fn check_transport<T: DeserializeOwned>(server: &Value) -> Result<(), String> {
    serde_path_to_error::deserialize::<_, T>(server)
        .map(drop)
        .map_err(|error| {
            let reason = describe_decode_error(error.inner());
            match error.path().to_string().as_str() {
                "." => reason,
                path => format!("{path}: {reason}"),
            }
        })
}

fn spawn_session_start(
    state: &Arc<ConnectionState>,
    cx: &ConnectionTo<Client>,
    responder: Responder<Value>,
    parts: Result<SessionParts, AcpError>,
) {
    match parts {
        Ok(parts)
            if parts
                .requested_id
                .as_ref()
                .is_some_and(|id| !is_session_id(&id.0)) =>
        {
            respond_error(&state.outbound, responder, invalid_params(SESSION_ID_RULE));
        }
        Ok(parts) => {
            let state = state.clone();
            let cx = cx.clone();
            let cancellation = responder.cancellation();
            spawn_session_task(state.outbound.clone(), responder, async move {
                start_session(&state, &cx, parts, cancellation).await
            });
        }
        Err(error) => respond_error(&state.outbound, responder, error),
    }
}

const MAX_SESSION_ID_BYTES: usize = 128;
const SESSION_ID_RULE: &str =
    "sessionId must be 1 to 128 letters, digits, _ or -, and must not start with -";

/// A requested id names a transcript and reaches the driver's command line, so it carries no path or option.
fn is_session_id(value: &str) -> bool {
    (1..=MAX_SESSION_ID_BYTES).contains(&value.len())
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn handle_close(state: &Arc<ConnectionState>, params: &Value, responder: Responder<Value>) {
    match decode_params::<CloseSessionRequest>(params, "session/close") {
        Ok(request) => {
            let state = state.clone();
            spawn_json_task(state.outbound.clone(), responder, async move {
                state
                    .close_session(&request.session_id.0)
                    .await
                    .map_err(|failure| close_error(&failure))?;
                serde_json::to_value(CloseSessionResponse::new())
                    .map_err(AcpError::into_internal_error)
            });
        }
        Err(error) => respond_error(&state.outbound, responder, error),
    }
}

/// A close that did not finish names the driver's failure, and says whether the limit dropped the last updates.
fn close_error(failure: &CloseFailure) -> AcpError {
    match &failure.driver {
        Some(driver) => close_failed(driver, failure.updates_lost),
        None => updates_lost(),
    }
}

fn valid_prompt_blocks(blocks: &[ContentBlock]) -> bool {
    !blocks.is_empty()
        && blocks
            .iter()
            .all(|block| matches!(block, ContentBlock::Text(_) | ContentBlock::ResourceLink(_)))
}

/// The reason a prompt is not passed on, or `None` when Claude Code can take it as one message.
fn prompt_refusal(blocks: &[ContentBlock]) -> Option<String> {
    if !valid_prompt_blocks(blocks) {
        let reason = "Only non-empty text and resource_link prompt blocks are supported";
        return Some(reason.to_owned());
    }
    let reason = if has_removed_path_character(blocks) {
        "the path of a linked file has a line break, a control character or a mark of writing direction, which would change the file it names; rename the file without them, or paste its text into the message"
    } else if has_empty_resource_path(blocks) {
        "a linked file has no path, so its address names no file; give the path of the file, or remove the link"
    } else if has_unreadable_resource_path(blocks) {
        "the path of a linked file is not text, because its escapes do not decode to UTF-8; rename the file to a UTF-8 name, or paste its text into the message"
    } else if let Some(host) = foreign_resource_host(blocks) {
        return Some(format!(
            "prompt refused: the linked file is on another computer ({host}); only files on this computer can be linked"
        ));
    } else {
        prompt_rules::refusal(&format_prompt_text(blocks))?
    };
    Some(format!("prompt refused: {reason}"))
}

/// Answers why a prompt does not start: an ended session says so and whether its last updates were dropped,
/// a closed one is gone, and otherwise a prompt is running.
fn refuse_prompt(
    state: &Arc<ConnectionState>,
    entry: Arc<SessionEntry>,
    session_key: String,
    responder: Responder<Value>,
) {
    let outbound = state.outbound.clone();
    if let Some(detail) = entry.ended_detail() {
        // Waits for the end to settle, so the answer knows whether the updates of that end were dropped.
        tokio::spawn(async move {
            let updates_lost = entry.end_settled().await;
            let error = agent_ended(&session_key, &detail, updates_lost);
            respond_error(&outbound, responder, error);
        });
    } else if entry.is_closed() {
        respond_error(&outbound, responder, session_not_found(&session_key));
    } else {
        respond_error(&outbound, responder, concurrent_prompt(&session_key));
    }
}

fn handle_prompt_request(
    state: &Arc<ConnectionState>,
    params: &Value,
    responder: Responder<Value>,
) {
    let request: PromptRequest = match decode_params(params, "session/prompt") {
        Ok(request) => request,
        Err(error) => return respond_error(&state.outbound, responder, error),
    };
    if let Some(reason) = prompt_refusal(&request.prompt) {
        return respond_error(&state.outbound, responder, invalid_params(&reason));
    }
    let session_key = request.session_id.0.to_string();
    let Some(entry) = state.get_session(&session_key) else {
        return respond_error(&state.outbound, responder, session_not_found(&session_key));
    };
    if entry.is_ready() && !entry.prompt_waiting() {
        return start_prompt_turn(state, entry, session_key, request.prompt, responder);
    }
    // Prompts are never queued: while one waits for a load, a second one is refused at once.
    if !entry.claim_waiting_prompt() {
        return refuse_prompt(state, entry, session_key, responder);
    }
    wait_for_load(state, entry, session_key, request.prompt, responder);
}

/// Holds a prompt while a load still sends its history: it starts once the session takes prompts, or ends cancelled.
fn wait_for_load(
    state: &Arc<ConnectionState>,
    entry: Arc<SessionEntry>,
    session_key: String,
    blocks: Vec<ContentBlock>,
    responder: Responder<Value>,
) {
    let mut cancels = entry.client_cancel_watch();
    let seen = *cancels.borrow_and_update();
    let cancelled = serde_json::to_value(PromptResponse::new(StopReason::Cancelled))
        .map_err(AcpError::into_internal_error);
    let state = state.clone();
    tokio::spawn(async move {
        let cancellation = responder.cancellation();
        let stopped = tokio::select! {
            biased;
            () = cancellation.cancelled() => true,
            () = wait_client_cancel(&mut cancels, seen) => true,
            () = entry.wait_ready() => false,
        };
        if stopped {
            // Released before the answer, so that a prompt the client sends after it is not refused.
            entry.release_waiting_prompt();
            respond(&state.outbound, responder, cancelled);
        } else {
            start_prompt_turn(&state, entry.clone(), session_key, blocks, responder);
            entry.release_waiting_prompt();
        }
    });
}

/// Resolves once the client has cancelled the session after the prompt was accepted.
async fn wait_client_cancel(cancels: &mut watch::Receiver<u64>, seen: u64) {
    loop {
        if *cancels.borrow_and_update() != seen {
            return;
        }
        if cancels.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Starts the turn of a prompt on a session that takes prompts, or answers why it cannot.
fn start_prompt_turn(
    state: &Arc<ConnectionState>,
    entry: Arc<SessionEntry>,
    session_key: String,
    blocks: Vec<ContentBlock>,
    responder: Responder<Value>,
) {
    match entry.start_turn() {
        Some((slot, cancel_rx)) => {
            let cancellation = responder.cancellation();
            let job = PromptJob {
                entry,
                slot,
                cancel_rx,
                cancellation,
                blocks,
            };
            spawn_prompt(job, responder, state.config.clone(), state.outbound.clone());
        }
        None => refuse_prompt(state, entry, session_key, responder),
    }
}

/// Hands the responder back unchanged when `method` is not a session method.
pub(crate) fn route_session_method(
    state: &Arc<ConnectionState>,
    cx: &ConnectionTo<Client>,
    method: &str,
    params: &Value,
    responder: Responder<Value>,
) -> Option<Responder<Value>> {
    match method {
        "session/new" => {
            let parts =
                decode_session_params::<NewSessionRequest>(params, "session/new").map(Into::into);
            spawn_session_start(state, cx, responder, parts);
        }
        "session/load" => {
            let parts =
                decode_session_params::<LoadSessionRequest>(params, "session/load").map(Into::into);
            spawn_session_start(state, cx, responder, parts);
        }
        "session/resume" => {
            let parts = decode_session_params::<ResumeSessionRequest>(params, "session/resume")
                .map(Into::into);
            spawn_session_start(state, cx, responder, parts);
        }
        "session/close" => handle_close(state, params, responder),
        "session/prompt" => handle_prompt_request(state, params, responder),
        _ => return Some(responder),
    }
    None
}

pub(crate) fn handle_unknown_or_uninit(state: &ConnectionState, responder: Responder<Value>) {
    if !state.initialized.load(std::sync::atomic::Ordering::SeqCst) {
        respond_error(
            &state.outbound,
            responder,
            invalid_request("initialize must be called before other requests"),
        );
    } else {
        respond_error(&state.outbound, responder, AcpError::request_cancelled());
    }
}

pub(crate) fn handle_unrecognized_method(outbound: &OutboundBudget, responder: Responder<Value>) {
    respond_error(outbound, responder, method_not_found());
}
