//! End-to-end tests using the official `Client.v1()` SDK from `agent-client-protocol` over `ByteStreams`.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CloseSessionRequest, InitializeRequest, NewSessionRequest, PromptRequest,
    RequestPermissionRequest, SessionId, SessionNotification, SessionUpdate, StopReason,
};
use agent_client_protocol::{Agent, Client, ConnectTo, Error as AcpError};
use evomix_host::acp::transport::byte_streams;
use evomix_host::acp::{AcpServer, Driver, DriverError, TurnOutcome};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock::selected;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::permission_context::selected_response;
use crate::permission_hook::denied;

/// Holds what a mock driver got back from its `PermissionRequest` hook.
pub(crate) type HookReply = Arc<Mutex<Option<Value>>>;

pub(crate) fn recorded_decision(hook_reply: &HookReply) -> TestResult<Value> {
    let reply = lock(hook_reply)
        .clone()
        .ok_or("the driver recorded no hook reply")?;
    Ok(reply["hookSpecificOutput"]["decision"].clone())
}

pub(crate) async fn read_hook_url(settings_path: &Path) -> Result<String, DriverError> {
    let text = tokio::fs::read_to_string(settings_path)
        .await
        .map_err(|error| DriverError::general(error.to_string()))?;
    let settings: Value =
        serde_json::from_str(&text).map_err(|error| DriverError::general(error.to_string()))?;
    settings
        .pointer("/hooks/PermissionRequest/0/hooks/0/url")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| DriverError::general("hook url missing in settings"))
}

/// A driver whose turns ask for a permission first, and end as a refusal unless they get it.
fn driver_asking_permission(tool_request: Value) -> (Arc<MockDriver>, HookReply) {
    let hook_reply = HookReply::default();
    let slot = hook_reply.clone();
    let driver = MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let slot = slot.clone();
        let mut hook_body = tool_request.clone();
        hook_body["session_id"] = json!(ctx.record.session_id.0.to_string());
        Box::pin(async move {
            let url = read_hook_url(&ctx.record.settings_path).await?;
            let reply = post_url(&url, &hook_body)
                .await
                .and_then(|reply| reply.json())
                .map_err(|error| DriverError::general(error.to_string()))?;
            let allowed =
                reply["hookSpecificOutput"]["decision"]["behavior"].as_str() == Some("allow");
            *lock(&slot) = Some(reply);
            Ok(if allowed {
                TurnOutcome::end_turn()
            } else {
                TurnOutcome::refusal()
            })
        })
    });
    (driver, hook_reply)
}

/// Starts a server for `driver`, and returns the client's end of the connection to it.
pub(crate) fn serve(
    driver: Arc<MockDriver>,
) -> (
    impl ConnectTo<Client>,
    JoinHandle<agent_client_protocol::Result<()>>,
) {
    let server = AcpServer::with_driver(driver as Arc<dyn Driver>);
    let (client_output, server_input) = tokio::io::duplex(64 * 1024);
    let (client_input, server_output) = tokio::io::duplex(64 * 1024);
    let server_task = tokio::spawn(async move { server.serve(server_input, server_output).await });
    (byte_streams(client_input, client_output), server_task)
}

pub(crate) async fn open_session(connection: &ConnectionTo<Agent>) -> Result<SessionId, AcpError> {
    let initialized = connection
        .send_request(InitializeRequest::new(ProtocolVersion::V1))
        .block_task()
        .await?;
    assert!(initialized.agent_capabilities.load_session);
    let session = connection
        .send_request(NewSessionRequest::new("/tmp"))
        .block_task()
        .await?;
    Ok(session.session_id)
}

pub(crate) fn text_prompt(session_id: &SessionId, text: &str) -> Result<PromptRequest, AcpError> {
    let block = serde_json::from_value(json!({"type": "text", "text": text}))
        .map_err(AcpError::into_internal_error)?;
    Ok(PromptRequest::new(session_id.clone(), vec![block]))
}

/// Runs a client that allows the tool once, and logs tools and permission requests as they arrive.
async fn prompt_and_allow(
    streams: impl ConnectTo<Client> + 'static,
    log: Arc<Mutex<Vec<String>>>,
) -> agent_client_protocol::Result<StopReason> {
    let permission_log = log.clone();
    Client
        .v1()
        .name("evomix-test-client")
        .on_receive_notification(
            async move |notification: SessionNotification, _connection| {
                if let SessionUpdate::ToolCall(tool_call) = &notification.update {
                    lock(&log).push(format!("tool_call:{}", tool_call.tool_call_id.0));
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _connection| {
                let tool_id = &request.tool_call.tool_call_id.0;
                lock(&permission_log).push(format!("permission:{tool_id}"));
                responder.respond(selected_response("allow-once"))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(streams, async move |connection: ConnectionTo<Agent>| {
            let session_id = open_session(&connection).await?;
            let prompt = text_prompt(&session_id, "run ls")?;
            let finished = connection.send_request(prompt).block_task().await?;
            let close = CloseSessionRequest::new(session_id);
            connection.send_request(close).block_task().await?;
            Ok(finished.stop_reason)
        })
        .await
}

fn assert_tool_call_logged_before_permission(log: &[String]) -> TestResult {
    let position_of = |prefix: &str| log.iter().position(|entry| entry.starts_with(prefix));
    let tool_call = position_of("tool_call:").ok_or("client saw tool_call")?;
    let permission = position_of("permission:").ok_or("client saw permission")?;
    assert!(
        tool_call < permission,
        "client saw tool_call before permission: {log:?}"
    );
    let tool_id = log[permission].trim_start_matches("permission:");
    assert_eq!(log[tool_call], format!("tool_call:{tool_id}"));
    Ok(())
}

#[tokio::test]
async fn official_client_allow_once_and_tool_ordering_over_byte_streams() -> TestResult {
    let (driver, hook_reply) = driver_asking_permission(json!({
        "tool_name": "Bash",
        "tool_input": {"command": "ls -la"},
        "permission_suggestions": []
    }));
    let (streams, server_task) = serve(driver.clone());
    let log = Arc::new(Mutex::new(Vec::new()));
    let stop_reason = prompt_and_allow(streams, log.clone())
        .await
        .map_err(|error| format!("sdk client failed: {error}"))?;

    assert_eq!(stop_reason, StopReason::EndTurn);
    assert_eq!(
        driver.record(0)?.close_count(),
        1,
        "session/close closed driver session"
    );
    assert_eq!(
        recorded_decision(&hook_reply)?,
        json!({"behavior": "allow", "updatedInput": {"command": "ls -la"}})
    );
    let log = lock(&log).clone();
    assert_tool_call_logged_before_permission(&log)?;
    let _ = tokio::time::timeout(Duration::from_secs(2), server_task).await;
    Ok(())
}

#[tokio::test]
async fn official_client_reject_with_reason_meta_reaches_hook_message() -> TestResult {
    let (driver, hook_reply) = driver_asking_permission(json!({
        "tool_name": "Bash",
        "tool_input": {"command": "rm -rf x"}
    }));
    let (streams, server_task) = serve(driver);
    let stop_reason = Client
        .v1()
        .on_receive_request(
            async move |_request: RequestPermissionRequest, responder, _connection| {
                responder.respond(selected("reject-with-reason", Some("Use ls instead"))?)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(streams, async move |connection: ConnectionTo<Agent>| {
            let session_id = open_session(&connection).await?;
            let prompt = text_prompt(&session_id, "remove")?;
            let finished = connection.send_request(prompt).block_task().await?;
            Ok(finished.stop_reason)
        })
        .await
        .map_err(|error| format!("sdk client failed: {error}"))?;

    assert_eq!(stop_reason, StopReason::Refusal);
    assert_eq!(recorded_decision(&hook_reply)?, denied("Use ls instead"));
    server_task.abort();
    Ok(())
}
