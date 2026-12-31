//! Claude Code ends while a prompt runs: the client hears of it once, from the answer or from a notice before it.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::DriverError;
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::wire_frames::{error_code, has_method, written_frames};
use crate::wire_harness::fast_config;
use crate::wire_session::{WireSession, asking_session};

const DETAIL: &str = "Claude Code did not stop in time, so EvoMix ended it";

/// A driver whose agent ends during the prompt, at once or when the prompt is cancelled.
fn driver_ending(on_cancel: bool) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |mut ctx, _index, _blocks| {
        Box::pin(async move {
            if on_cancel {
                let _ = ctx.cancel_rx.changed().await;
            }
            ctx.record.agent_end.ended(DETAIL);
            Err(DriverError::model_error("agent_ended", DETAIL))
        })
    })
}

/// The details of the notices about an end that were written before the response, and after it.
fn end_notices(session: &WireSession, answer: &Value) -> TestResult<(Vec<Value>, Vec<Value>)> {
    let frames = written_frames(&session.client)?;
    let answered = frames
        .iter()
        .position(|frame| frame == answer)
        .ok_or("no answer was written")?;
    let details = |frames: &[Value]| -> Vec<Value> {
        let problems = frames
            .iter()
            .filter(|frame| has_method(frame, "_evomix/problem"));
        let ends = problems.filter(|frame| frame["params"]["kind"] == json!("agent_ended"));
        ends.map(|frame| frame["params"]["detail"].clone())
            .collect()
    };
    Ok((details(&frames[..answered]), details(&frames[answered..])))
}

#[tokio::test]
async fn a_cancel_that_forces_the_end_says_so_before_the_answer() -> TestResult {
    let session = asking_session(driver_ending(true), fast_config()).await?;
    let pending = session.start_prompt("work", 1).await?;
    session.cancel().await?;
    let answer = pending.wait().await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );

    let refused = session.prompt("after").await?;
    assert_eq!(error_code(&refused), Some(-32002), "{refused}");
    let notices = end_notices(&session, &answer)?;
    assert_eq!(notices, (vec![json!(DETAIL)], Vec::new()));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_lost_event_does_not_hide_the_end() -> TestResult {
    let session = asking_session(driver_ending(true), fast_config()).await?;
    let pending = session.start_prompt("work", 1).await?;
    let url = session.record.hook_url("PostToolUse")?;
    assert_eq!(post_url(&url, &json!("not an object")).await?.status, 400);
    let answer = pending.wait().await?;
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("hook_fault"),
        "{answer}"
    );

    let refused = session.prompt("after").await?;
    assert_eq!(error_code(&refused), Some(-32002), "{refused}");
    let notices = end_notices(&session, &answer)?;
    assert_eq!(notices, (vec![json!(DETAIL)], Vec::new()));
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// The server then closes the driver itself, which is an end of its own.
#[tokio::test]
async fn an_end_is_said_once_when_the_cancel_hangs_too() -> TestResult {
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_millis(200);
    let session = asking_session(driver_ending(true), config).await?;
    *lock(&session.record.cancel_delay) = Duration::from_secs(30);
    let pending = session.start_prompt("work", 1).await?;
    session.cancel().await?;
    let answer = pending.wait().await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );

    let refused = session.prompt("after").await?;
    assert_eq!(error_code(&refused), Some(-32002), "{refused}");
    let notices = end_notices(&session, &answer)?;
    assert_eq!(notices, (vec![json!(DETAIL)], Vec::new()));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_end_that_the_answer_names_gets_no_notice() -> TestResult {
    let session = asking_session(driver_ending(false), fast_config()).await?;
    let answer = session.prompt("work").await?;
    let data = &answer["error"]["data"];
    assert_eq!(data["kind"], json!("agent_ended"), "{answer}");
    assert_eq!(data["detail"], json!(DETAIL), "{answer}");

    let refused = session.prompt("after").await?;
    assert_eq!(error_code(&refused), Some(-32002), "{refused}");
    assert_eq!(end_notices(&session, &answer)?, (Vec::new(), Vec::new()));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_client_that_closes_the_session_hears_of_no_end() -> TestResult {
    let session = asking_session(driver_ending(true), fast_config()).await?;
    let pending = session.start_prompt("work", 1).await?;
    session.stop("session/close", &pending).await?;
    let answer = pending.wait().await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );
    assert_eq!(end_notices(&session, &answer)?, (Vec::new(), Vec::new()));
    session.client.shutdown_and_join().await??;
    Ok(())
}
