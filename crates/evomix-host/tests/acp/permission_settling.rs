//! Everything that ends a permission request: a bad answer, a cancel, the expiry, a disconnect.

use std::time::Duration;

use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::RequestPermissionResponse;
use evomix_host::acp::permissions::{
    CANCELLED_MESSAGE, INVALID_OPTION_MESSAGE, MULTI_QUESTION_GUIDANCE,
};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use crate::TestResult;
use crate::http_client::path_of;
use crate::mock::{
    MockPermissionChannel, ReceivedPermission, cancelled_outcome, eventually, selected,
};
use crate::permission_hook::{decision_of, denied};
use crate::receiver_setup::{
    AMPLE_QUEUE, LONG_EXPIRY, ReceiverSetup, permission_body, receiver_config,
};

/// Asks to run `command`, answers for the client, and returns the request and the decision.
async fn settle(
    setup: &ReceiverSetup,
    command: &str,
    answer: Result<RequestPermissionResponse, AcpError>,
) -> TestResult<(ReceivedPermission, Value)> {
    let hook = setup.post_bash_permission(json!({"command": command}));
    let received = setup.mock.next_permission().await?;
    setup.mock.answer(&received.id, answer);
    Ok((received, hook.decision().await?))
}

#[tokio::test]
async fn unknown_option_cancelled_and_errors_all_deny_and_late_answers_are_ignored() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let (_, decision) = settle(&setup, "whoami", selected("allow-everything", None)).await?;
    assert_eq!(decision, denied(INVALID_OPTION_MESSAGE));
    assert!(!setup.any_tool_ran());
    assert_eq!(setup.receiver.pending_permission_count(), 0);
    setup.receiver.close();

    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let (received, decision) = settle(&setup, "pwd", cancelled_outcome()).await?;
    assert_eq!(decision, denied(CANCELLED_MESSAGE));
    let order_after = setup.mock.order_summary();
    setup.select_option(&received, "allow-once");
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(setup.mock.order_summary(), order_after);
    assert!(setup.mock.cancelled_ids().is_empty());
    setup.receiver.close();

    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let (_, decision) = settle(&setup, "id", Err(AcpError::request_cancelled())).await?;
    assert_eq!(decision["behavior"], json!("deny"));
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn cancel_pending_permissions_denies_immediately_with_interrupt_false() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let hooks = ["c1", "c2"].map(|command| setup.post_bash_permission(json!({"command": command})));
    let _ = setup.mock.next_permission().await?;
    let _ = setup.mock.next_permission().await?;
    assert_eq!(setup.receiver.pending_permission_count(), 2);

    setup.receiver.cancel_pending_permissions();
    for hook in hooks {
        let reply = hook.reply_within(Duration::from_millis(500)).await?;
        assert_eq!(decision_of(&reply)?, denied(CANCELLED_MESSAGE));
    }
    eventually(|| setup.receiver.pending_permission_count() == 0).await?;
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn a_cancel_ends_a_question_the_client_never_takes_when_there_is_no_expiry() -> TestResult {
    let mock = MockPermissionChannel::with_stalled_room();
    let setup = ReceiverSetup::start_with(
        mock,
        receiver_config("acp-live", Duration::ZERO),
        AMPLE_QUEUE,
    )
    .await?;
    let hook = setup.post_bash_permission(json!({"command": "pwd"}));
    // The count rises before the question waits for the client's room, so the cancel comes after that wait starts.
    eventually(|| setup.receiver.pending_permission_count() == 1).await?;
    setup.receiver.cancel_pending_permissions();
    let reply = hook.reply_within(Duration::from_secs(5)).await?;
    assert_eq!(decision_of(&reply)?, denied(CANCELLED_MESSAGE));
    eventually(|| setup.receiver.pending_permission_count() == 0).await?;
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn expiry_denies_http_sends_cancel_request_and_ignores_late_reply() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", Duration::from_millis(80)).await?;
    let hook = setup.post_bash_permission(json!({"command": "sleep 1"}));
    let received = setup.mock.next_permission().await?;
    let decision = hook.decision().await?;
    assert_eq!(decision["behavior"], json!("deny"));
    assert_eq!(decision["interrupt"], json!(false));
    let message = decision["message"].as_str();
    assert!(message.is_some_and(|text| !text.is_empty()));

    let cancelled = setup.mock.cancelled_ids();
    assert_eq!(
        cancelled.iter().filter(|id| **id == received.id).count(),
        1,
        "$/cancel_request sent once for the exact request id"
    );

    let order_after = setup.mock.order_summary();
    setup.select_option(&received, "allow-once");
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        setup.mock.order_summary(),
        order_after,
        "late client reply after expiry must be ignored"
    );
    assert_eq!(
        setup.mock.cancelled_ids(),
        cancelled,
        "cancel_request not repeated"
    );
    setup.receiver.close();
    Ok(())
}

/// Posts a permission hook over a connection that the test can close before the reply.
async fn post_over_stream(setup: &ReceiverSetup) -> TestResult<TcpStream> {
    let path = path_of(&setup.receiver.hook_url("PermissionRequest"))?;
    let body = permission_body("Bash", json!({"command": "ls"}), json!([]));
    let body = serde_json::to_vec(&body)?;
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let mut stream = TcpStream::connect(("127.0.0.1", setup.receiver.port())).await?;
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body).await?;
    Ok(stream)
}

#[tokio::test]
async fn http_disconnect_settles_ticket_and_ignores_late_answer() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let stream = post_over_stream(&setup).await?;
    let received = setup.mock.next_permission().await?;
    assert_eq!(setup.receiver.pending_permission_count(), 1);

    // Claude Code closes the connection when it withdraws the question.
    drop(stream);
    eventually(|| setup.receiver.pending_permission_count() == 0).await?;
    eventually(|| setup.mock.cancelled_ids().contains(&received.id)).await?;
    assert!(!setup.any_tool_ran());

    setup.select_option(&received, "allow-once");
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(!setup.any_tool_ran());

    // The receiver still serves other hooks.
    let next = json!({
        "session_id": "s-live-hook", "tool_name": "Read", "tool_input": {}, "tool_use_id": "toolu_after"
    });
    assert_eq!(setup.post("PreToolUse", &next).await?.status, 200);
    setup.receiver.close();
    Ok(())
}

/// Checks that Claude Code gets guidance at once, although the client could show a form.
async fn assert_declined_without_request(questions: Value) -> TestResult {
    let config = receiver_config("acp-live", LONG_EXPIRY);
    let setup =
        ReceiverSetup::start_with(MockPermissionChannel::new(true), config, AMPLE_QUEUE).await?;
    let hook = setup.post_permission("AskUserQuestion", questions, Value::Null);
    let reply = hook
        .reply_within(Duration::from_millis(500))
        .await
        .map_err(|err| {
            format!("unsupported AskUserQuestion must answer HTTP immediately, not hang: {err}")
        })?;
    assert_eq!(decision_of(&reply)?, denied(MULTI_QUESTION_GUIDANCE));

    assert!(
        setup.mock.sent_permissions().is_empty(),
        "no session/request_permission sent for unsupported question"
    );
    let order = setup.mock.order_summary();
    assert!(
        !order.iter().any(|tag| tag == "elicitation/create"),
        "no elicitation/create sent in M1"
    );
    assert!(
        !setup.tools_updated_to("failed").is_empty(),
        "unsupported question tool closed as failed"
    );
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn ask_user_question_unsupported_always_denies_without_permission_or_form_request()
-> TestResult {
    assert_declined_without_request(json!({
        "questions": [
            {"question": "Color?", "header": "Color", "options": [{"label": "Red"}, {"label": "Blue"}]},
            {"question": "Lang?", "header": "Lang", "options": [{"label": "Rust"}, {"label": "Go"}]}
        ]
    }))
    .await?;
    assert_declined_without_request(json!({
        "questions": [{"question": "Pick?", "header": "P", "options": [{"label": "A"}, {"label": "B"}], "multiSelect": true}]
    }))
    .await
}
