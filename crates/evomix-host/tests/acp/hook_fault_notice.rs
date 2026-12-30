//! The hook fault of a session is reported as a problem when no prompt says it, and only to a client that asked.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::TurnOutcome;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::wire_frames::{error_code, has_method, response_index, written_frames};
use crate::wire_harness::fast_config;
use crate::wire_session::{WireSession, asking_session};

const HOOK_FAULT_CODE: i64 = -32603;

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
    let frames = written_frames(&session.client)?;
    Ok(frames
        .into_iter()
        .filter(|frame| has_method(frame, "_evomix/problem"))
        .collect())
}

fn problem_written(session: &WireSession) -> bool {
    problems(session).is_ok_and(|found| !found.is_empty())
}

#[tokio::test]
async fn a_lost_event_while_no_prompt_runs_is_reported_once_with_the_error_text() -> TestResult {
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
        refused["error"]["message"], detail,
        "the notice repeats the text of the error: {refused}"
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
