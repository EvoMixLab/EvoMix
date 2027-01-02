//! A turn can be stopped until it has its answer, also while its last updates go out.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};
use evomix_host::acp::{AcpServerConfig, DriverError, TurnOutcome};
use serde_json::json;

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock::eventually_within;
use crate::mock_driver::MockDriver;
use crate::wire_harness::fast_config;
use crate::wire_session::{WireSession, asking_session};

/// More than the server queues for a client that takes nothing, so the last updates have to wait.
const UPDATES: usize = 500;
const PAYLOAD_BYTES: usize = 20 * 1024;

/// A busy computer needs its time for so much text.
const PATIENCE: Duration = Duration::from_secs(10);

/// How a turn ends that nobody stops.
#[derive(Debug, Clone, Copy)]
enum End {
    Done,
    Error,
    LostEvent,
    AgentEnded,
}

#[tokio::test]
async fn a_turn_stopped_while_its_last_updates_go_out_is_cancelled() -> TestResult {
    let mut wrong = Vec::new();
    for (end, stop) in [
        (End::LostEvent, "session/cancel"),
        (End::LostEvent, "session/close"),
        (End::LostEvent, "$/cancel_request"),
        (End::AgentEnded, "session/cancel"),
        (End::Error, "session/cancel"),
        (End::Done, "session/cancel"),
    ] {
        let sent = Arc::new(AtomicUsize::new(0));
        let config = AcpServerConfig {
            update_queue_capacity: UPDATES,
            ..fast_config()
        };
        let session = asking_session(driver_ending(end, sent.clone()), config).await?;
        session.client.set_reading(false);
        let pending = session.start_prompt("go", 1).await?;
        eventually_within(PATIENCE, || sent.load(Ordering::SeqCst) == UPDATES).await?;
        if matches!(end, End::LostEvent) {
            let url = session.record.hook_url("PostToolUse")?;
            assert_eq!(post_url(&url, &json!("not an object")).await?.status, 400);
            eventually_within(PATIENCE, || session.record.cancel_count() == 1).await?;
        }

        session.stop(stop, &pending).await?;
        session.client.set_reading(true);

        let reply = pending.wait_within(PATIENCE).await?;
        if reply["result"]["stopReason"] != json!("cancelled") {
            wrong.push(format!("{end:?}, {stop}: {reply}"));
        }
        let unsaid = match end {
            End::LostEvent => Some("hook_fault"),
            End::AgentEnded => Some("agent_ended"),
            End::Done | End::Error => None,
        };
        if let Some(kind) = unsaid
            && stop != "session/close"
        {
            // The answer does not say it any more.
            eventually_within(PATIENCE, || says(&session, kind)).await?;
        }
        session.client.shutdown_and_join().await??;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

fn says(session: &WireSession, kind: &str) -> bool {
    let kind = json!(kind).to_string();
    let lines = session.client.raw_lines();
    lines.iter().any(|line| line.contains(&kind))
}

/// A driver that sends all its updates and then ends the turn like this.
fn driver_ending(end: End, sent: Arc<AtomicUsize>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |mut ctx, _index, _blocks| {
        let sent = sent.clone();
        Box::pin(async move {
            for _ in 0..UPDATES {
                ctx.record.updates.send(large_update()).await?;
                sent.fetch_add(1, Ordering::SeqCst);
            }
            match end {
                End::Done => Ok(TurnOutcome::end_turn()),
                End::Error => Err(DriverError::model_error("overloaded", "try again later")),
                End::AgentEnded => {
                    ctx.record.agent_end.ended("it has crashed");
                    Err(DriverError::model_error("agent_ended", "it has crashed"))
                }
                End::LostEvent => {
                    let _ = ctx.cancel_rx.changed().await;
                    Ok(TurnOutcome::cancelled())
                }
            }
        })
    })
}

fn large_update() -> SessionUpdate {
    let text = TextContent::new("x".repeat(PAYLOAD_BYTES));
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(text)))
}

/// More text than a reading client takes in the cancel fallback, so the turn's updates still go out when its
/// session is started again.
const SLOW_PAYLOAD_BYTES: usize = 48 * 1024;
/// Short enough that the updates are still going out when the server closes the session.
const SLOW_CANCEL_FALLBACK: Duration = Duration::from_millis(10);

fn slow_update() -> SessionUpdate {
    let text = TextContent::new("x".repeat(SLOW_PAYLOAD_BYTES));
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(text)))
}

/// A driver that sends its updates and then ignores the cancel of a lost event, so the server closes it.
fn driver_ignoring_cancel(sent: Arc<AtomicUsize>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |mut ctx, _index, _blocks| {
        let sent = sent.clone();
        Box::pin(async move {
            for _ in 0..UPDATES {
                ctx.record.updates.send(slow_update()).await?;
                sent.fetch_add(1, Ordering::SeqCst);
            }
            let _ = ctx.cancel_rx.changed().await;
            std::future::pending().await
        })
    })
}

#[tokio::test]
async fn a_prompt_whose_session_is_started_again_keeps_its_own_error() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let config = AcpServerConfig {
        update_queue_capacity: UPDATES,
        cancel_fallback: SLOW_CANCEL_FALLBACK,
        ..fast_config()
    };
    let driver = driver_ignoring_cancel(sent.clone());
    let session = asking_session(driver.clone(), config).await?;
    let pending = session.start_prompt("go", 1).await?;
    eventually_within(PATIENCE, || sent.load(Ordering::SeqCst) == UPDATES).await?;
    let url = session.record.hook_url("PostToolUse")?;
    assert_eq!(post_url(&url, &json!("not an object")).await?.status, 400);
    eventually_within(PATIENCE, || session.record.close_count() == 1).await?;

    // The client starts the same session again while the last updates of the prompt still go out.
    let resumed = session
        .client
        .start_call(
            "session/resume",
            json!({"sessionId": session.id, "cwd": "/tmp", "mcpServers": []}),
        )
        .await?;
    eventually_within(PATIENCE, || driver.count() == 2).await?;

    let answer = pending.wait_within(PATIENCE).await?;
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("hook_fault"),
        "the prompt keeps the error of its own turn: {answer}"
    );
    let resumed = resumed.wait_within(PATIENCE).await?;
    assert!(resumed.get("result").is_some(), "{resumed}");
    session.client.shutdown_and_join().await??;
    Ok(())
}
