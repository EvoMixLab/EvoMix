//! A hook fault ends the running prompt with its reason, and later prompts on the session repeat it.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::TurnOutcome;
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::{path_of, post_url, raw_http_unread_body};
use crate::mock_driver::MockDriver;
use crate::wire_frames::error_code;
use crate::wire_session::WireSession;

const OVER_LIMIT_BYTES: usize = 33 * 1024 * 1024;

/// A driver whose first prompt runs until it is cancelled; later prompts end at once.
fn driver_holding_first_prompt() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                let mut cancel_rx = ctx.cancel_rx.clone();
                tokio::select! {
                    _ = cancel_rx.changed() => {}
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {}
                }
                return Ok(TurnOutcome::cancelled());
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

fn driver_ending_every_turn() -> Arc<MockDriver> {
    MockDriver::with_prompt(|_ctx, _index, _blocks| {
        Box::pin(async move { Ok(TurnOutcome::end_turn()) })
    })
}

/// A driver that needs a moment to stop, as Claude Code does.
fn driver_slow_to_stop() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let mut cancel_rx = ctx.cancel_rx.clone();
            let _ = cancel_rx.changed().await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            Ok(TurnOutcome::cancelled())
        })
    })
}

fn port_of(url: &str) -> TestResult<u16> {
    let rest = url
        .strip_prefix("http://127.0.0.1:")
        .ok_or("hook URL is not on loopback")?;
    let port = rest.split('/').next().unwrap_or_default();
    let port: u16 = port.parse()?;
    Ok(port)
}

fn assert_hook_fault(frame: &Value, reason: &str, session_id: &str) {
    assert_eq!(error_code(frame), Some(-32603), "{frame}");
    let message = frame["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(reason),
        "the fault reason reaches the client: {frame}"
    );
    assert!(
        message.contains("no longer knows") && message.contains("open it again"),
        "the fault says EvoMix lost track and how to recover: {frame}"
    );
    assert_eq!(
        frame["error"]["data"]["kind"],
        json!("hook_fault"),
        "{frame}"
    );
    assert_eq!(frame["error"]["data"]["detail"], json!(reason), "{frame}");
    assert_eq!(
        frame["error"]["data"]["sessionId"],
        json!(session_id),
        "{frame}"
    );
}

#[tokio::test]
async fn a_refused_hook_body_ends_the_running_prompt_with_its_reason() -> TestResult {
    let session = WireSession::start(driver_holding_first_prompt()).await?;
    let pending = session.start_prompt("go", 1).await?;

    let url = session.record.hook_url("PreToolUse")?;
    let reply = post_url(&url, &json!("not an object")).await?;
    assert_eq!(reply.status, 400);

    let frame = pending.wait().await?;
    assert_hook_fault(
        &frame,
        "PreToolUse hook refused: body is not a JSON object",
        &session.id,
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_driver_that_ignores_the_cancel_does_not_hide_the_fault() -> TestResult {
    let driver = MockDriver::with_prompt(|_ctx, _index, _blocks| {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(TurnOutcome::end_turn())
        })
    });
    let session = WireSession::start(driver).await?;
    let pending = session.start_prompt("go", 1).await?;

    let url = session.record.hook_url("PreToolUse")?;
    let reply = post_url(&url, &json!("not an object")).await?;
    assert_eq!(reply.status, 400);

    // The server closes the session of such a driver, but the person has not cancelled anything.
    let frame = pending.wait_within(Duration::from_secs(8)).await?;
    assert_hook_fault(
        &frame,
        "PreToolUse hook refused: body is not a JSON object",
        &session.id,
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_oversized_hook_body_ends_the_running_prompt_the_same_way() -> TestResult {
    let session = WireSession::start(driver_holding_first_prompt()).await?;
    let pending = session.start_prompt("go", 1).await?;

    let url = session.record.hook_url("PostToolUse")?;
    let reply = raw_http_unread_body(
        port_of(&url)?,
        &path_of(&url)?,
        vec![b' '; OVER_LIMIT_BYTES],
    )
    .await?;
    assert_eq!(reply.status, 413);

    let frame = pending.wait().await?;
    assert_hook_fault(
        &frame,
        "PostToolUse hook refused: body could not be read in full",
        &session.id,
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// The answer to a cancel is `cancelled`, whatever else has happened. The next prompt still says what is wrong.
#[tokio::test]
async fn a_client_that_stops_a_faulted_turn_gets_the_answer_to_its_cancel() -> TestResult {
    for method in ["session/cancel", "session/close"] {
        let session = WireSession::start(driver_slow_to_stop()).await?;
        let mut stopping = session.record.cancel_watch.subscribe();
        let pending = session.start_prompt("go", 1).await?;
        let url = session.record.hook_url("PostToolUse")?;
        assert_eq!(post_url(&url, &json!("not an object")).await?.status, 400);
        stopping.wait_for(|count| *count > 0).await?;

        if method == "session/cancel" {
            session.cancel().await?;
        } else {
            let close = json!({"sessionId": session.id});
            session.client.call_result(method, close).await?;
        }

        let frame = pending.wait().await?;
        assert_eq!(
            frame["result"]["stopReason"],
            json!("cancelled"),
            "{method}: {frame}"
        );
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn a_fault_between_prompts_fails_later_prompts_without_reaching_the_driver() -> TestResult {
    let session = WireSession::start(driver_ending_every_turn()).await?;
    let first = session.prompt("first").await?;
    assert_eq!(first["result"]["stopReason"], json!("end_turn"));

    let url = session.record.hook_url("PostToolUse")?;
    let reply = post_url(&url, &json!("not an object")).await?;
    assert_eq!(reply.status, 400);

    // The refused hook is never delivered, so the session stays failed until it is closed.
    for text in ["second", "third"] {
        let refused = session.prompt(text).await?;
        assert_hook_fault(
            &refused,
            "PostToolUse hook refused: body is not a JSON object",
            &session.id,
        );
    }
    assert_eq!(
        session.record.prompt_count(),
        1,
        "the driver receives no prompt after a fault"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_unreadable_permission_request_does_not_fault_the_session() -> TestResult {
    let session = WireSession::start(driver_ending_every_turn()).await?;

    // A refused permission request is denied and shown as a failed tool call; the session keeps running.
    let url = session.record.hook_url("PermissionRequest")?;
    let reply = post_url(&url, &json!("not an object")).await?;
    assert_eq!(reply.status, 200);

    let after = session.prompt("after").await?;
    assert_eq!(after["result"]["stopReason"], json!("end_turn"), "{after}");
    session.client.shutdown_and_join().await??;
    Ok(())
}
