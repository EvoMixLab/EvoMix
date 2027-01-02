//! The hook fault of a session is reported as a problem when no prompt says it, and only to a client that asked.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::{AcpServerConfig, TurnOutcome};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::wire_frames::{error_code, has_method, response_index, written_frames};
use crate::wire_harness::{WireClient, fast_config};
use crate::wire_session::{WireSession, asking_session};

const HOOK_FAULT_CODE: i64 = -32603;
const CONCURRENT_PROMPT_CODE: i64 = -31002;

/// A driver whose first prompt waits until `release` is set, then ends its turn.
fn driver_holding_first_prompt(release: watch::Receiver<bool>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |_ctx, index, _blocks| {
        let mut release = release.clone();
        Box::pin(async move {
            if index == 0 {
                let _ = release.wait_for(|done| *done).await;
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

/// A driver whose first prompt ends as soon as it is cancelled.
fn driver_cancelled_by_fault() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                let mut cancel_rx = ctx.cancel_rx.clone();
                let _ = cancel_rx.changed().await;
                return Ok(TurnOutcome::cancelled());
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

/// Refuses a hook body, which makes the session lose an event.
async fn lose_an_event(session: &WireSession) -> TestResult {
    let url = session.record.hook_url("PostToolUse")?;
    let reply = post_url(&url, &json!("not an object")).await?;
    assert_eq!(reply.status, 400);
    Ok(())
}

/// The `_evomix/problem` notices written so far.
fn problems(session: &WireSession) -> TestResult<Vec<Value>> {
    problems_on(&session.client)
}

fn problems_on(client: &WireClient) -> TestResult<Vec<Value>> {
    let frames = written_frames(client)?;
    Ok(frames
        .into_iter()
        .filter(|frame| has_method(frame, "_evomix/problem"))
        .collect())
}

fn problem_written(session: &WireSession) -> bool {
    problems(session).is_ok_and(|found| !found.is_empty())
}

#[tokio::test]
async fn a_lost_event_while_no_prompt_runs_is_reported_once_with_its_reason() -> TestResult {
    let session = asking_session(MockDriver::new(), fast_config()).await?;
    lose_an_event(&session).await?;
    eventually(|| problem_written(&session)).await?;

    let found = problems(&session)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["params"]["kind"], json!("hook_fault"), "{found:?}");
    assert_eq!(
        found[0]["params"]["sessionId"],
        json!(session.id),
        "{found:?}"
    );
    let detail = found[0]["params"]["detail"].clone();

    let refused = session.prompt("after the event").await?;
    assert_eq!(error_code(&refused), Some(HOOK_FAULT_CODE), "{refused}");
    assert_eq!(
        refused["error"]["data"]["detail"], detail,
        "the notice carries the reason that the error data carries: {refused}"
    );
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    let reason = detail.as_str().unwrap_or_default();
    assert!(
        !reason.is_empty() && message.contains(reason) && reason.len() < message.len(),
        "the message still says the reason, within the longer sentence: {refused}"
    );
    assert!(
        !reason.contains("open it again"),
        "the notice carries the reason, not the advice: {found:?}"
    );
    let later = session.prompt("and again").await?;
    assert_eq!(error_code(&later), Some(HOOK_FAULT_CODE), "{later}");
    assert_eq!(
        problems(&session)?.len(),
        1,
        "the notice is sent once per session"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_prompt_that_reports_the_fault_leaves_no_notice() -> TestResult {
    let session = asking_session(driver_cancelled_by_fault(), fast_config()).await?;
    let pending = session.start_prompt("work", 1).await?;
    lose_an_event(&session).await?;
    let answer = pending.wait().await?;
    assert_eq!(error_code(&answer), Some(HOOK_FAULT_CODE), "{answer}");
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("hook_fault"),
        "{answer}"
    );

    let later = session.prompt("after").await?;
    assert_eq!(error_code(&later), Some(HOOK_FAULT_CODE), "{later}");
    assert!(
        problems(&session)?.is_empty(),
        "the prompt that said the fault is the only report"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_fault_that_lands_while_a_cancelled_prompt_ends_is_reported_after_its_answer()
-> TestResult {
    let (release, gate) = watch::channel(false);
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_secs(5);
    let session = asking_session(driver_holding_first_prompt(gate), config).await?;
    let pending = session.start_prompt("work", 1).await?;
    let answer_id = pending.id();
    session.cancel().await?;
    eventually(|| session.record.cancel_count() == 1).await?;
    lose_an_event(&session).await?;
    release.send_replace(true);

    let answer = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );
    eventually(|| problem_written(&session)).await?;

    let frames = written_frames(&session.client)?;
    let answered =
        response_index(&frames, &answer_id).ok_or("the prompt answer was not written")?;
    let notice = frames
        .iter()
        .position(|frame| has_method(frame, "_evomix/problem"))
        .ok_or("no hook_fault notice was written")?;
    assert!(
        answered < notice,
        "the notice follows the answer: {frames:?}"
    );
    assert_eq!(
        frames[notice]["params"]["kind"],
        json!("hook_fault"),
        "{frames:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver whose first prompt ends once it is cancelled and `release` is set, as a driver that is slow to stop does.
fn driver_stopping_after_release(release: watch::Receiver<bool>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |ctx, index, _blocks| {
        let mut release = release.clone();
        Box::pin(async move {
            if index == 0 {
                let mut cancel_rx = ctx.cancel_rx.clone();
                let _ = cancel_rx.changed().await;
                let _ = release.wait_for(|done| *done).await;
                return Ok(TurnOutcome::cancelled());
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

/// A config whose cancel fallback is long enough that a driver which is slow to stop is not taken for one that ignores cancel.
fn slow_to_stop_config() -> AcpServerConfig {
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_secs(5);
    config
}

/// The positions of the `_evomix/problem` notices among `frames`.
fn problem_indices(frames: &[Value]) -> Vec<usize> {
    frames
        .iter()
        .enumerate()
        .filter(|(_, frame)| has_method(frame, "_evomix/problem"))
        .map(|(index, _)| index)
        .collect()
}

#[tokio::test]
async fn a_turn_the_client_stops_after_a_fault_is_answered_cancelled_and_then_reported()
-> TestResult {
    let (release, gate) = watch::channel(false);
    let session =
        asking_session(driver_stopping_after_release(gate), slow_to_stop_config()).await?;
    let pending = session.start_prompt("work", 1).await?;
    let answer_id = pending.id();
    lose_an_event(&session).await?;
    eventually(|| session.record.cancel_count() == 1).await?;
    session.cancel().await?;
    // The server reads the cancel before this prompt, and the turn still runs, so the prompt is refused.
    let probe = session.prompt("probe").await?;
    assert_eq!(error_code(&probe), Some(CONCURRENT_PROMPT_CODE), "{probe}");
    release.send_replace(true);

    let answer = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );
    eventually(|| problem_written(&session)).await?;
    let frames = written_frames(&session.client)?;
    let answered =
        response_index(&frames, &answer_id).ok_or("the prompt answer was not written")?;
    let notices = problem_indices(&frames);
    assert_eq!(notices.len(), 1, "exactly one notice: {frames:?}");
    assert!(
        answered < notices[0],
        "the notice follows the answer: {frames:?}"
    );
    assert_eq!(
        frames[notices[0]]["params"]["kind"],
        json!("hook_fault"),
        "{frames:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_turn_the_client_closes_after_a_fault_gets_no_notice() -> TestResult {
    let (release, gate) = watch::channel(false);
    let session =
        asking_session(driver_stopping_after_release(gate), slow_to_stop_config()).await?;
    let pending = session.start_prompt("work", 1).await?;
    lose_an_event(&session).await?;
    eventually(|| session.record.cancel_count() == 1).await?;
    // The close waits for the prompt's answer, which needs the driver to stop first.
    let closed = session
        .client
        .start_call("session/close", json!({"sessionId": session.id}))
        .await?;
    release.send_replace(true);

    let answer = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );
    let closed = closed.wait().await?;
    assert!(closed.get("error").is_none(), "{closed}");
    // The refusal comes after the answer; a closed session writes nothing more.
    let refused = session.prompt("after close").await?;
    assert_eq!(error_code(&refused), Some(-32002), "{refused}");
    assert!(
        problems(&session)?.is_empty(),
        "a closed session sends no notice"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_lost_event_during_the_start_is_written_after_the_answer() -> TestResult {
    let (release, gate) = watch::channel(false);
    let driver = MockDriver::new();
    driver.on_create(move |_record| {
        let mut gate = gate.clone();
        Box::pin(async move {
            let _ = gate.wait_for(|done| *done).await;
            Ok(())
        })
    });
    let client = WireClient::start(driver.clone());
    let capabilities = json!({"_meta": {"evomix/problem": true, "evomix/messageTaken": true}});
    client.initialize_with(json!(1), capabilities).await?;
    let pending = client
        .start_call("session/new", json!({"cwd": "/tmp", "mcpServers": []}))
        .await?;
    let answer_id = pending.id();
    // The driver holds its start until the event is lost, so the fault is recorded before the answer.
    eventually(|| driver.count() == 1).await?;
    let url = driver.record(0)?.hook_url("PostToolUse")?;
    let reply = post_url(&url, &json!("not an object")).await?;
    assert_eq!(reply.status, 400);
    release.send_replace(true);

    let answer = pending.wait().await?;
    assert!(answer.get("error").is_none(), "{answer}");
    eventually(|| problems_on(&client).is_ok_and(|found| !found.is_empty())).await?;
    let frames = written_frames(&client)?;
    let answered = response_index(&frames, &answer_id).ok_or("the answer was not written")?;
    let notices = problem_indices(&frames);
    assert_eq!(notices.len(), 1, "{frames:?}");
    assert!(
        answered < notices[0],
        "the notice follows the answer: {frames:?}"
    );
    assert_eq!(
        frames[notices[0]]["params"]["kind"],
        json!("hook_fault"),
        "{frames:?}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_client_that_did_not_ask_gets_no_hook_fault_notice() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    lose_an_event(&session).await?;
    let refused = session.prompt("after the event").await?;
    assert_eq!(error_code(&refused), Some(HOOK_FAULT_CODE), "{refused}");
    assert!(
        problems(&session)?.is_empty(),
        "a client that did not ask gets no notice"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_closed_session_releases_its_driver_session() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let record = session.record.clone();
    let closed = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert!(closed.get("error").is_none(), "{closed}");
    eventually(|| record.session_dropped()).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_connection_that_ends_releases_its_driver_sessions() -> TestResult {
    let session = asking_session(MockDriver::new(), fast_config()).await?;
    let record = session.record.clone();
    session.client.shutdown_and_join().await??;
    eventually(|| record.session_dropped()).await?;
    Ok(())
}

#[tokio::test]
async fn a_second_lost_event_does_not_replace_the_first_report() -> TestResult {
    let session = asking_session(MockDriver::new(), fast_config()).await?;
    lose_an_event(&session).await?;
    eventually(|| problem_written(&session)).await?;
    let first = problems(&session)?;
    assert_eq!(first.len(), 1, "{first:?}");
    let detail = first[0]["params"]["detail"].clone();

    let other = session.record.hook_url("PreToolUse")?;
    assert_eq!(post_url(&other, &json!("not an object")).await?.status, 400);
    let refused = session.prompt("after").await?;
    assert_eq!(error_code(&refused), Some(HOOK_FAULT_CODE), "{refused}");
    assert_eq!(
        refused["error"]["data"]["detail"], detail,
        "the first reason stays: {refused}"
    );
    let reason = detail.as_str().unwrap_or_default();
    assert!(reason.contains("PostToolUse"), "{detail}");
    assert_eq!(
        problems(&session)?.len(),
        1,
        "a lost event is reported once per session"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}
