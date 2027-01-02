//! `_evomix/own_work`: the work that Claude Code starts itself, and a cancel that stops it.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::StopReason;
use evomix_host::acp::outgoing::OwnWorkEnd;
use evomix_host::acp::{DriverError, TurnOutcome};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::notices::message_chunk;
use crate::wire_frames::{error_code, has_method, written_frames};
use crate::wire_harness::WireClient;
use crate::wire_session::WireSession;

fn asking_for_own_work() -> Value {
    json!({"_meta": {"evomix/ownWork": true}})
}

/// Opens a session for a client that sends `capabilities` in `initialize`.
async fn open_with(capabilities: Value) -> TestResult<(Arc<MockDriver>, WireSession)> {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client.initialize_with(json!(1), capabilities).await?;
    let session = WireSession::open_first(client, &driver).await?;
    Ok((driver, session))
}

/// Flushes the queued updates and notices, then returns every frame written so far.
async fn settle(session: &WireSession) -> TestResult<Vec<Value>> {
    session.record.updates.flush().await?;
    let refused = session.client.call("probe/method", json!({})).await?;
    assert_eq!(error_code(&refused), Some(-32601), "{refused}");
    written_frames(&session.client)
}

fn own_work_params(frames: &[Value]) -> Vec<&Value> {
    frames
        .iter()
        .filter(|frame| has_method(frame, "_evomix/own_work"))
        .map(|frame| &frame["params"])
        .collect()
}

#[tokio::test]
async fn initialize_advertises_own_work_in_agent_capabilities_meta() -> TestResult {
    let client = WireClient::start(MockDriver::new());
    let reply = client.initialize().await?;
    assert_eq!(
        reply["result"]["agentCapabilities"]["_meta"]["evomix/ownWork"],
        json!(true),
        "{reply}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn own_work_reaches_only_a_client_that_asked_with_the_boolean_true() -> TestResult {
    let (_driver, session) = open_with(json!({"_meta": {"evomix/ownWork": 1}})).await?;
    session.record.updates.own_work_started().await?;
    session
        .record
        .updates
        .own_work_ended(OwnWorkEnd::Stopped {
            stop_reason: StopReason::EndTurn,
        })
        .await?;
    let frames = settle(&session).await?;
    assert!(
        own_work_params(&frames).is_empty(),
        "own work was not asked for: {frames:?}"
    );
    Ok(())
}

#[tokio::test]
async fn own_work_starts_and_ends_around_its_updates() -> TestResult {
    let (_driver, session) = open_with(asking_for_own_work()).await?;
    let updates = &session.record.updates;
    updates.own_work_started().await?;
    updates.send(message_chunk("Own ")?).await?;
    updates
        .own_work_ended(OwnWorkEnd::Stopped {
            stop_reason: StopReason::EndTurn,
        })
        .await?;
    updates.send(message_chunk("After.")?).await?;
    let frames = settle(&session).await?;

    let methods: Vec<&str> = frames
        .iter()
        .filter_map(|frame| frame.get("method").and_then(Value::as_str))
        .filter(|method| *method == "session/update" || method.starts_with("_evomix/"))
        .collect();
    assert_eq!(
        methods,
        [
            "_evomix/own_work",
            "session/update",
            "_evomix/own_work",
            "session/update"
        ],
        "{frames:?}"
    );
    let params = own_work_params(&frames);
    assert_eq!(
        params[0],
        &json!({"sessionId": session.id, "state": "started"}),
        "{frames:?}"
    );
    assert_eq!(
        params[1],
        &json!({"sessionId": session.id, "state": "ended", "stopReason": "end_turn"}),
        "{frames:?}"
    );
    Ok(())
}

#[tokio::test]
async fn own_work_that_ends_with_an_error_carries_the_error_of_a_prompt() -> TestResult {
    let (_driver, session) = open_with(asking_for_own_work()).await?;
    let error = DriverError::rate_limit("API Error: Rate limit reached");
    session.record.updates.own_work_started().await?;
    session
        .record
        .updates
        .own_work_ended(OwnWorkEnd::Failed { error })
        .await?;
    let frames = settle(&session).await?;
    let params = own_work_params(&frames);
    assert_eq!(
        params[1],
        &json!({
            "sessionId": session.id,
            "state": "ended",
            "error": {
                "code": -31001,
                "message": "Model API error: rate_limit",
                "data": {"kind": "rate_limit", "detail": "API Error: Rate limit reached"}
            }
        }),
        "{frames:?}"
    );
    Ok(())
}

#[tokio::test]
async fn cancel_without_a_prompt_stops_own_work_once_and_nothing_while_idle() -> TestResult {
    let (_driver, session) = open_with(asking_for_own_work()).await?;
    let updates = &session.record.updates;
    updates.own_work_started().await?;
    updates.send(message_chunk("Own.")?).await?;

    session.cancel().await?;
    session.cancel().await?;
    eventually(|| session.record.cancel_count() == 1).await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        session.record.cancel_count(),
        1,
        "a second cancel of the same work does not reach the driver again"
    );
    assert_eq!(session.record.prompt_count(), 0, "no prompt ran");

    updates
        .own_work_ended(OwnWorkEnd::Stopped {
            stop_reason: StopReason::Cancelled,
        })
        .await?;
    session.cancel().await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        session.record.cancel_count(),
        1,
        "nothing runs, so a cancel does nothing"
    );

    updates.own_work_started().await?;
    session.cancel().await?;
    eventually(|| session.record.cancel_count() == 2).await?;
    Ok(())
}

#[tokio::test]
async fn a_cancel_while_a_prompt_runs_does_not_stop_own_work_too() -> TestResult {
    let driver = crate::cancel::driver_waiting_for_cancel();
    let client = WireClient::start(driver.clone());
    client
        .initialize_with(json!(1), asking_for_own_work())
        .await?;
    let session = WireSession::open_first(client, &driver).await?;
    session.record.updates.own_work_started().await?;
    let pending = session.start_prompt("hello", 1).await?;

    session.cancel().await?;
    eventually(|| session.record.cancel_count() == 1).await?;
    let reply = pending.wait().await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        session.record.cancel_count(),
        1,
        "the cancel stopped the prompt, not the work beside it"
    );
    // The close asks the work to stop once. Claude Code reports that the stopped work has ended.
    session.client.close_write().await?;
    eventually(|| session.record.cancel_count() == 2).await?;
    session
        .record
        .updates
        .own_work_ended(OwnWorkEnd::Stopped {
            stop_reason: StopReason::Cancelled,
        })
        .await?;
    session.client.join_server().await??;
    assert_eq!(
        session.record.cancel_count(),
        2,
        "the close asked the work of Claude Code to stop, once"
    );
    Ok(())
}

#[tokio::test]
async fn a_prompt_after_a_cancel_of_own_work_waits_for_that_cancel_to_end() -> TestResult {
    let cancelled = Arc::new(AtomicUsize::new(0));
    let seen = cancelled.clone();
    let driver = MockDriver::with_prompt(move |ctx, _index, _blocks| {
        seen.store(
            ctx.record.cancel_finished.load(Ordering::SeqCst),
            Ordering::SeqCst,
        );
        Box::pin(async { Ok(TurnOutcome::end_turn()) })
    });
    let client = WireClient::start(driver.clone());
    client
        .initialize_with(json!(1), asking_for_own_work())
        .await?;
    let session = WireSession::open_first(client, &driver).await?;
    *lock(&session.record.cancel_delay) = Duration::from_millis(300);
    session.record.updates.own_work_started().await?;

    session
        .client
        .send_notification("session/cancel", json!({"sessionId": session.id}))
        .await?;
    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.record.cancel_count(), 1);
    assert_eq!(
        cancelled.load(Ordering::SeqCst),
        1,
        "the prompt reached the driver only after the cancel of own work ended"
    );
    // Claude Code reports that the stopped work has ended, so the close has nothing to wait for.
    session
        .record
        .updates
        .own_work_ended(OwnWorkEnd::Stopped {
            stop_reason: StopReason::Cancelled,
        })
        .await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}
