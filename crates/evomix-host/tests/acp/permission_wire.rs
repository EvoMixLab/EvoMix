//! A permission request on the wire: what precedes it, and what ends it.

use std::time::Duration;

use evomix_host::acp::permissions::{CONNECTION_LOST_MESSAGE, EXPIRED_MESSAGE};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::permission_hook::{decision_of, denied};
use crate::wire_frames::{has_method, written_frames};
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

fn assert_tool_call_precedes_permission(frames: &[Value], tool_call_id: &Value) -> TestResult {
    let tool_call = frames
        .iter()
        .position(|frame| {
            has_method(frame, "session/update")
                && frame.pointer("/params/update/sessionUpdate") == Some(&json!("tool_call"))
        })
        .ok_or("tool_call update on wire missing")?;
    let permission = frames
        .iter()
        .position(|frame| has_method(frame, "session/request_permission"))
        .ok_or("session/request_permission on wire missing")?;
    assert!(
        tool_call < permission,
        "tool_call must be written before session/request_permission"
    );
    let update = &frames[tool_call]["params"]["update"];
    assert_eq!(update.get("status"), Some(&json!("pending")));
    assert_eq!(update.get("toolCallId"), Some(tool_call_id));
    Ok(())
}

#[tokio::test]
async fn permission_ordering_and_reject_with_reason_wire_meta_exact() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let hook = session.post_permission("Bash", json!({"command": "rm -rf build"}), json!([]))?;

    let permission = session.client.next_permission_request().await?;
    assert_eq!(permission["params"]["sessionId"], json!(session.id));
    let tool_call_id = permission["params"]["toolCall"]["toolCallId"].clone();
    assert!(tool_call_id.is_string());
    assert_tool_call_precedes_permission(&written_frames(&session.client)?, &tool_call_id)?;

    // Send raw JSON-RPC response bytes with exact nesting and outer _meta.
    let raw_response = format!(
        r#"{{"jsonrpc":"2.0","id":{id},"result":{{"outcome":{{"outcome":"selected","optionId":"reject-with-reason"}},"_meta":{{"evomix/reason":"Use ls instead of rm"}}}}}}"#,
        id = permission["id"]
    );
    session.client.send_text_line(&raw_response).await?;
    assert_eq!(hook.decision().await?, denied("Use ls instead of rm"));

    eventually(|| {
        let updates = session.client.session_updates(&session.id);
        updates.iter().any(|update| {
            update.get("toolCallId") == Some(&tool_call_id)
                && update.get("status") == Some(&json!("failed"))
        })
    })
    .await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn approval_expiry_denies_http_sends_cancel_request_and_ignores_late_reply() -> TestResult {
    let mut config = fast_config();
    config.approval_expiry = Duration::from_millis(150);
    let session = WireSession::start_with(MockDriver::new(), config).await?;
    let hook = session.post_permission("Bash", json!({"command": "pwd"}), json!([]))?;
    let permission = session.client.next_permission_request().await?;
    assert_eq!(hook.decision().await?, denied(EXPIRED_MESSAGE));

    let cancel_note = || {
        let notes = session.client.cancel_request_notifications();
        notes
            .into_iter()
            .find(|note| note.pointer("/params/requestId") == Some(&permission["id"]))
    };
    eventually(|| cancel_note().is_some()).await?;
    let cancel_note = cancel_note().ok_or("cancel notification missing")?;
    assert_eq!(
        cancel_note.pointer("/params/requestId"),
        Some(&permission["id"])
    );
    assert!(
        cancel_note.get("id").is_none(),
        "$/cancel_request is a notification"
    );

    // Late reply after expiry is ignored without crashing or reviving tool. The prompt round trip after it
    // orders the count below after any cancel that the SDK might still send for the dropped request.
    session.select_option(&permission, "allow-once").await?;
    let prompt_after = session.prompt("still alive").await?;
    assert_eq!(prompt_after["result"]["stopReason"], json!("end_turn"));
    assert_eq!(
        session.client.cancels_of(&permission["id"]),
        1,
        "$/cancel_request is sent once for the request"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_question_the_client_never_takes_is_denied_at_the_hook_expiry() -> TestResult {
    let mut config = fast_config();
    // Far longer than showing the call takes, so the expiry is the only thing that ends the wait.
    config.approval_expiry = Duration::from_secs(2);
    let session = WireSession::start_with(MockDriver::new(), config).await?;
    // The client never reads, and the 1 MiB announcement fits the outbound budget, so the question is shown and then waits.
    session.client.set_reading(false);
    let command = "x".repeat(1 << 20);
    let hook = session.post_permission("Bash", json!({"command": command}), json!([]))?;
    let decision = decision_of(&hook.reply_within(Duration::from_secs(10)).await?)?;
    assert_eq!(
        decision,
        denied("Permission request expired before the user answered."),
        "{decision}"
    );
    session.client.set_reading(true);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_question_not_shown_before_its_expiry_is_denied_as_not_forwarded() -> TestResult {
    let mut config = fast_config();
    config.approval_expiry = Duration::from_millis(200);
    // The call waits this long for a tool call that never comes, so the question cannot be shown before its expiry.
    config.pairing_wait = Duration::from_secs(5);
    let session = WireSession::start_with(MockDriver::new(), config).await?;
    let hook = session.post_permission("Bash", json!({"command": "ls"}), json!([]))?;
    let decision = decision_of(&hook.reply_within(Duration::from_secs(10)).await?)?;
    assert_eq!(
        decision,
        denied("Permission request could not be forwarded to the client"),
        "{decision}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_client_that_disconnects_during_a_question_denies_with_what_to_do() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let hook = session.post_permission("Bash", json!({"command": "pwd"}), json!([]))?;
    let _permission = session.client.next_permission_request().await?;

    session.client.close_write().await?;
    let decision = hook.decision().await?;
    assert_eq!(decision, denied(CONNECTION_LOST_MESSAGE), "{decision}");
    assert!(
        CONNECTION_LOST_MESSAGE.contains("Reconnect"),
        "{CONNECTION_LOST_MESSAGE}"
    );
    session.client.join_server().await??;
    Ok(())
}

#[tokio::test]
async fn client_cancel_naming_a_permission_id_leaves_the_hook_waiting() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let hook = session.post_permission("Bash", json!({"command": "pwd"}), json!([]))?;
    let permission = session.client.next_permission_request().await?;

    // The id names a request the agent made, which the client cannot cancel, so the hook keeps waiting.
    session
        .client
        .send_notification("$/cancel_request", json!({"requestId": permission["id"]}))
        .await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        session.client.cancel_request_notifications().is_empty(),
        "a cancel the client sent is not echoed back to it"
    );

    session.select_option(&permission, "allow-once").await?;
    assert_eq!(hook.decision().await?["behavior"], json!("allow"));
    let prompt_after = session.prompt("still alive").await?;
    assert_eq!(prompt_after["result"]["stopReason"], json!("end_turn"));
    session.client.shutdown_and_join().await??;
    Ok(())
}
