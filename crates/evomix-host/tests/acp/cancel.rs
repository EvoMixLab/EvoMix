//! `session/cancel` and `$/cancel_request` while a turn runs, and while none does.

use std::sync::Arc;
use std::time::{Duration, Instant};

use evomix_host::acp::{DriverError, TurnOutcome};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::wire_frames::{error_code, written_frames};
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

/// A driver that reports a normal end of the turn, but holds the first prompt until it is cancelled.
pub(crate) fn driver_waiting_for_cancel() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                let mut cancel_rx = ctx.cancel_rx.clone();
                tokio::select! {
                    _ = cancel_rx.changed() => {},
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {},
                }
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

async fn assert_next_prompt_ends_turn(session: &WireSession, text: &str) -> TestResult {
    let reply = session.prompt(text).await?;
    assert_eq!(reply["result"]["stopReason"], json!("end_turn"));
    Ok(())
}

/// Checks that the server never responded to a notification, which carries no id.
fn assert_only_requests_got_a_response(session: &WireSession) -> TestResult {
    for frame in written_frames(&session.client)? {
        if frame.get("result").is_some() || frame.get("error").is_some() {
            assert!(
                frame.get("id").and_then(Value::as_i64).is_some(),
                "every response has request id: {frame}"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn session_cancel_during_prompt_returns_cancelled_once_and_session_reusable() -> TestResult {
    let session = WireSession::start(driver_waiting_for_cancel()).await?;
    let pending_prompt = session.start_prompt("long task", 1).await?;

    let start = Instant::now();
    session.cancel().await?;
    session.cancel().await?;

    let reply = pending_prompt.wait().await?;
    assert_eq!(
        reply["result"],
        json!({"stopReason": "cancelled"}),
        "cancel overrides driver's end_turn and is not error: {reply}"
    );
    assert!(reply.get("error").is_none());
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "cancel took {:?}",
        start.elapsed()
    );

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_only_requests_got_a_response(&session)?;
    eventually(|| session.record.cancel_count() == 1).await?;
    assert_eq!(
        session.record.cancel_count(),
        1,
        "double session/cancel calls driver.cancel at most once"
    );

    assert_next_prompt_ends_turn(&session, "after cancel").await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn dollar_cancel_request_for_prompt_returns_cancelled_not_32800() -> TestResult {
    let session = WireSession::start(driver_waiting_for_cancel()).await?;
    let pending = session.start_prompt("long", 1).await?;

    session
        .client
        .send_notification("$/cancel_request", json!({"requestId": pending.id()}))
        .await?;
    let reply = pending.wait().await?;
    assert_eq!(
        reply["result"]["stopReason"],
        json!("cancelled"),
        "$/cancel_request must yield cancelled stopReason: {reply}"
    );
    assert!(
        reply.get("error").is_none(),
        "must NOT be -32800 error: {reply}"
    );
    eventually(|| session.record.cancel_count() == 1).await?;

    assert_next_prompt_ends_turn(&session, "after $/cancel_request").await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver whose first turn ignores cancels, as Claude Code does while it retries after a 401.
pub(crate) fn driver_ignoring_cancel() -> Arc<MockDriver> {
    MockDriver::with_prompt(|_ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                tokio::time::sleep(Duration::from_secs(60)).await;
                return Err(DriverError::rate_limit("401 backoff exhausted"));
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

#[tokio::test]
async fn cancel_never_blocks_dispatch_even_with_slow_driver_cancel() -> TestResult {
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_millis(200);
    let session = WireSession::start_with(driver_ignoring_cancel(), config).await?;
    *lock(&session.record.cancel_delay) = Duration::from_millis(500);
    let pending = session.start_prompt("hang on 401", 1).await?;

    let start = Instant::now();
    session.cancel().await?;

    // The server must answer other requests while driver.cancel() is still sleeping for 500 ms.
    let probe = session.client.call("probe/method", json!({})).await?;
    assert_eq!(error_code(&probe), Some(-32601));
    assert!(
        start.elapsed() < Duration::from_millis(250),
        "dispatch loop blocked by cancel: {:?}",
        start.elapsed()
    );

    let reply = pending.wait_within(Duration::from_millis(1500)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    assert!(
        start.elapsed() < Duration::from_millis(1200),
        "cancel fallback elapsed too long: {:?}",
        start.elapsed()
    );

    let next = session.prompt("next after 401 hang").await?;
    assert_eq!(
        error_code(&next),
        Some(-32002),
        "a session whose driver ignored cancel is closed, not reused: {next}"
    );
    assert_eq!(
        session.record.cancel_count(),
        1,
        "driver.cancel was called once for hung turn"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancelled_turn_ends_only_after_driver_cancel_returns() -> TestResult {
    let session = WireSession::start(driver_waiting_for_cancel()).await?;
    *lock(&session.record.cancel_delay) = Duration::from_millis(400);
    let pending = session.start_prompt("cancel me", 1).await?;

    let start = Instant::now();
    session.cancel().await?;
    let reply = pending.wait_within(Duration::from_secs(2)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    // A cancel still in flight when the turn ends could reach the next turn's prompt.
    assert!(
        start.elapsed() >= Duration::from_millis(400),
        "the turn ended before driver.cancel returned: {:?}",
        start.elapsed()
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn cancel_on_idle_session_does_not_send_interrupt_to_driver() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;

    session.cancel().await?;
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(
        session.record.cancel_count(),
        0,
        "idle session/cancel must not call driver.cancel (no Esc when idle)"
    );

    assert_next_prompt_ends_turn(&session, "after idle cancel").await?;
    assert_eq!(session.record.cancel_count(), 0);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn cancel_notification_is_silent_and_unknown_sessions_are_ignored() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;

    for params in [
        json!({"sessionId": "unknown-session"}),
        json!({}),
        json!({"sessionId": "x"}),
    ] {
        session
            .client
            .send_notification("session/cancel", params)
            .await?;
    }

    // Send a follow-up request: its response must arrive without any cancel response frame.
    let probe = session
        .client
        .call("some/unimplemented-probe", json!({}))
        .await?;
    assert_eq!(error_code(&probe), Some(-32601));
    tokio::time::sleep(Duration::from_millis(50)).await;
    for frame in session.client.notifications() {
        assert!(
            frame.get("id").is_none(),
            "no response frame may be emitted for session/cancel: {frame}"
        );
    }
    assert_eq!(
        session.record.cancel_count(),
        0,
        "cancel for unknown session never touches another session"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn cancel_the_driver_ignores_closes_the_driver_and_next_prompt_finds_no_session() -> TestResult
{
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_millis(200);
    let session = WireSession::start_with(driver_ignoring_cancel(), config).await?;
    let pending = session.start_prompt("hang on 401", 1).await?;
    session.cancel().await?;

    let reply = pending.wait_within(Duration::from_millis(1500)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    eventually(|| session.record.close_count() == 1).await?;

    let next = session.prompt("again").await?;
    assert_eq!(error_code(&next), Some(-32002), "{next}");
    Ok(())
}

/// A driver whose turn fails when it is cancelled, as a turn does that Claude Code tears down.
fn driver_failing_on_cancel() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let mut cancel_rx = ctx.cancel_rx.clone();
            tokio::time::sleep(Duration::from_millis(120)).await;
            let _ = cancel_rx.changed().await;
            Err(DriverError::general("turn aborted by interrupt"))
        })
    })
}

/// Cancels as ACP asks of a client, which also has to answer its open permission requests. The answer comes
/// after the agent's `$/cancel_request`, so that notification is the one that settles the question.
async fn cancel_with_open_permission(session: &WireSession, permission: &Value) -> TestResult {
    session.cancel().await?;
    eventually(|| {
        session
            .client
            .cancel_request_notifications()
            .iter()
            .any(|note| note.pointer("/params/requestId") == Some(&permission["id"]))
    })
    .await?;
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});
    session
        .client
        .respond(permission["id"].clone(), cancelled)
        .await
}

#[tokio::test]
async fn cancel_with_pending_permission_settles_http_deny_and_client_cancelled_is_idempotent()
-> TestResult {
    let session = WireSession::start(driver_failing_on_cancel()).await?;
    let pending_prompt = session.start_prompt("run tool", 1).await?;

    let hook = session.post_permission("Bash", json!({"command": "ls"}), json!([]))?;
    let permission = session.client.next_permission_request().await?;
    assert_eq!(permission["params"]["sessionId"], json!(session.id));

    cancel_with_open_permission(&session, &permission).await?;
    let decision = hook.decision().await?;
    assert_eq!(
        decision["behavior"],
        json!("deny"),
        "pending permission settled as HTTP deny on cancel"
    );
    assert_eq!(
        decision["interrupt"],
        json!(false),
        "Esc interrupts turn, permission deny uses interrupt false"
    );

    let prompt_reply = pending_prompt.wait().await?;
    assert_eq!(
        prompt_reply["result"]["stopReason"],
        json!("cancelled"),
        "cancel-caused driver error suppressed: {prompt_reply}"
    );
    let withdrawn_requests = session.client.cancel_request_notifications();
    let withdrawals = withdrawn_requests
        .iter()
        .filter(|note| note.pointer("/params/requestId") == Some(&permission["id"]))
        .count();
    assert_eq!(
        withdrawals, 1,
        "session/cancel sends $/cancel_request once for the outstanding permission request"
    );
    assert_eq!(session.record.cancel_count(), 1);
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// Holds the first turn until it is cancelled, and keeps the second turn running long enough for a hook to arrive.
fn driver_cancelled_then_slow() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                let mut cancel_rx = ctx.cancel_rx.clone();
                tokio::select! {
                    _ = cancel_rx.changed() => {},
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {},
                }
            } else {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

#[tokio::test]
async fn permission_in_the_turn_after_a_cancel_is_asked_again() -> TestResult {
    let session = WireSession::start(driver_cancelled_then_slow()).await?;
    let cancelled = session.start_prompt("first", 1).await?;
    session.cancel().await?;
    cancelled.wait().await?;

    let next_turn = session.start_prompt("second", 2).await?;
    let hook = session.post_permission("Bash", json!({"command": "ls"}), json!([]))?;
    let permission = session.client.next_permission_request().await?;
    session.select_option(&permission, "allow-once").await?;

    let decision = hook.decision().await?;
    assert_eq!(decision["behavior"], json!("allow"), "{decision}");
    next_turn.wait().await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver whose cancelled turn ends `delay` after cancel, so a hook posted meanwhile belongs to that turn.
fn driver_ending_after_cancel(delay: Duration) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                let mut cancel_rx = ctx.cancel_rx.clone();
                tokio::select! {
                    _ = cancel_rx.changed() => {},
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {},
                }
                tokio::time::sleep(delay).await;
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

#[tokio::test]
async fn permission_hook_after_cancel_is_denied_without_a_client_prompt() -> TestResult {
    let session =
        WireSession::start(driver_ending_after_cancel(Duration::from_millis(500))).await?;
    let pending_prompt = session.start_prompt("run tool", 1).await?;

    session.cancel().await?;
    eventually(|| session.record.cancel_count() == 1).await?;
    let hook = session.post_permission("Bash", json!({"command": "ls"}), json!([]))?;

    let prompt = session
        .client
        .next_permission_within(Duration::from_millis(200))
        .await?;
    assert!(
        prompt.is_none(),
        "a permission asked after cancel must not reach the client: {prompt:?}"
    );
    let decision = hook.decision().await?;
    assert_eq!(decision["behavior"], json!("deny"));
    assert_eq!(decision["message"], json!("Cancelled by user"));

    let prompt_reply = pending_prompt.wait().await?;
    assert_eq!(prompt_reply["result"]["stopReason"], json!("cancelled"));
    session.client.shutdown_and_join().await??;
    Ok(())
}
