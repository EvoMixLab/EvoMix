//! A client that reads too late is told which updates were dropped: by the answer to its close, or by the answer to its
//! prompt and a notice when Claude Code ended by itself. A client that reads in time gets every update.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};
use evomix_host::acp::{AcpServerConfig, DriverError, TurnOutcome};
use serde_json::json;

use crate::TestResult;
use crate::mock::eventually_within;
use crate::mock_driver::MockDriver;
use crate::wire_harness::{WireClient, fast_config};
use crate::wire_session::{WireSession, asking_session};

/// More updates than a connection takes before it waits for its client, so the last of them have to wait.
const UPDATES: usize = 500;
/// Big enough that the updates fill the connection's 8 MiB budget, where the flush starts to wait.
const PAYLOAD_BYTES: usize = 20 * 1024;
/// A close gives the stopped turn 5 s to answer and its last updates 5 s more, so the client reads after both.
const UNREAD_WINDOW: Duration = Duration::from_secs(15);
/// Longer than the 5 s that an ended session gives its last updates, so they are dropped before the client reads.
const LATE_READ: Duration = Duration::from_secs(7);
/// How often the own work of Claude Code sends an update while its session closes.
const OWN_WORK_PACE: Duration = Duration::from_millis(5);
const PATIENCE: Duration = Duration::from_secs(20);

#[tokio::test]
async fn a_close_whose_client_reads_too_late_reports_the_updates_as_lost() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let session = WireSession::start_with(stopped_driver(sent.clone()), unread_config()).await?;
    session.client.set_reading(false);
    let prompt = session.start_prompt("go", 1).await?;
    let close = session
        .client
        .start_call("session/close", json!({"sessionId": session.id}))
        .await?;
    eventually_within(PATIENCE, || sent.load(Ordering::SeqCst) == UPDATES).await?;
    tokio::time::sleep(UNREAD_WINDOW).await;
    session.client.set_reading(true);

    let answer = close.wait_within(PATIENCE).await?;
    assert_eq!(answer["error"]["code"], json!(-31000), "{answer}");
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("updates_lost"),
        "{answer}"
    );
    assert!(
        large_updates(&session) < UPDATES,
        "the limit dropped some of the updates"
    );
    let stopped = prompt.wait_within(PATIENCE).await?;
    assert_eq!(
        stopped["result"]["stopReason"],
        json!("cancelled"),
        "{stopped}"
    );
    let again = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert_eq!(again["result"], json!({}), "{again}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_failed_close_whose_client_reads_too_late_reports_both() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let session = WireSession::start_with(stopped_driver(sent.clone()), unread_config()).await?;
    session
        .record
        .fail_close(DriverError::general("the driver refused to close"));
    session.client.set_reading(false);
    let prompt = session.start_prompt("go", 1).await?;
    let close = session
        .client
        .start_call("session/close", json!({"sessionId": session.id}))
        .await?;
    eventually_within(PATIENCE, || sent.load(Ordering::SeqCst) == UPDATES).await?;
    tokio::time::sleep(UNREAD_WINDOW).await;
    session.client.set_reading(true);

    let answer = close.wait_within(PATIENCE).await?;
    assert_eq!(answer["error"]["code"], json!(-31000), "{answer}");
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("close_failed"),
        "{answer}"
    );
    let detail = answer["error"]["data"]["detail"]
        .as_str()
        .unwrap_or_default();
    let message = answer["error"]["message"].as_str().unwrap_or_default();
    for text in [detail, message] {
        assert!(
            text.contains("the driver refused to close")
                && text.contains("last updates were also dropped"),
            "both the failure and the dropped updates are named: {answer}"
        );
    }
    let stopped = prompt.wait_within(PATIENCE).await?;
    assert_eq!(
        stopped["result"]["stopReason"],
        json!("cancelled"),
        "{stopped}"
    );
    // The driver failed to close, so the identifier stays held until a second close answers.
    let again = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert_eq!(again["result"], json!({}), "{again}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_session_that_ended_by_itself_tells_a_late_client_what_was_dropped() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let session = asking_session(ending_driver(sent.clone()), unread_config()).await?;
    session.client.set_reading(false);
    let prompt = session.start_prompt("go", 1).await?;
    eventually_within(PATIENCE, || sent.load(Ordering::SeqCst) == UPDATES).await?;
    tokio::time::sleep(LATE_READ).await;
    session.client.set_reading(true);

    let answer = prompt.wait_within(PATIENCE).await?;
    assert_eq!(answer["error"]["code"], json!(-31000), "{answer}");
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("agent_ended"),
        "{answer}"
    );
    let message = answer["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("dropped"),
        "the answer says that the updates were dropped: {answer}"
    );
    eventually_within(PATIENCE, || {
        problem_kinds(&session.client).contains(&"updates_lost".to_owned())
    })
    .await?;
    assert!(
        large_updates(&session) < UPDATES,
        "the limit dropped some of the updates"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_close_whose_driver_sends_after_the_queue_stopped_reports_updates_lost() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let session = WireSession::start_with(stopped_driver(sent.clone()), unread_config()).await?;
    session.record.send_on_close(1, large_update());
    session.client.set_reading(false);
    let prompt = session.start_prompt("go", 1).await?;
    let close = session
        .client
        .start_call("session/close", json!({"sessionId": session.id}))
        .await?;
    eventually_within(PATIENCE, || sent.load(Ordering::SeqCst) == UPDATES).await?;
    tokio::time::sleep(UNREAD_WINDOW).await;
    session.client.set_reading(true);

    let answer = close.wait_within(PATIENCE).await?;
    assert_eq!(answer["error"]["code"], json!(-31000), "{answer}");
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("updates_lost"),
        "a refused send of the driver is a loss, not a failed close: {answer}"
    );
    assert_eq!(session.record.close_count(), 1, "the driver closed once");
    let stopped = prompt.wait_within(PATIENCE).await?;
    assert_eq!(
        stopped["result"]["stopReason"],
        json!("cancelled"),
        "{stopped}"
    );
    let again = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert_eq!(again["result"], json!({}), "{again}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_close_while_own_work_keeps_sending_reports_updates_lost() -> TestResult {
    let refused = Arc::new(AtomicUsize::new(0));
    let session = WireSession::start_with(own_work_driver(refused.clone()), fast_config()).await?;
    let release = session.record.hold_close();
    session.start_prompt("go", 1).await?.wait().await?;
    let close = session
        .client
        .start_call("session/close", json!({"sessionId": session.id}))
        .await?;
    // The own work sends until the queue has stopped, and its next send is refused; the close waits for `release`.
    eventually_within(PATIENCE, || refused.load(Ordering::SeqCst) == 1).await?;
    let _ = release.send(true);

    let answer = close.wait_within(PATIENCE).await?;
    assert_eq!(answer["error"]["code"], json!(-31000), "{answer}");
    assert_eq!(
        answer["error"]["data"]["kind"],
        json!("updates_lost"),
        "the own work's refused updates are named: {answer}"
    );
    let again = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert_eq!(again["result"], json!({}), "{again}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A stopped turn sends its whole backlog after the cancel, so the fallback has to outlast it on a loaded host.
fn unread_config() -> AcpServerConfig {
    AcpServerConfig {
        update_queue_capacity: UPDATES,
        cancel_fallback: Duration::from_secs(10),
        ..fast_config()
    }
}

/// A turn that waits for its stop, and then sends every update at once.
fn stopped_driver(sent: Arc<AtomicUsize>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |mut ctx, _index, _blocks| {
        let sent = sent.clone();
        Box::pin(async move {
            let _ = ctx.cancel_rx.changed().await;
            for _ in 0..UPDATES {
                ctx.record.updates.send(large_update()).await?;
                sent.fetch_add(1, Ordering::SeqCst);
            }
            Ok(TurnOutcome::cancelled())
        })
    })
}

/// A turn that sends every update and then ends Claude Code, as a crash does.
fn ending_driver(sent: Arc<AtomicUsize>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let sent = sent.clone();
        Box::pin(async move {
            for _ in 0..UPDATES {
                ctx.record.updates.send(large_update()).await?;
                sent.fetch_add(1, Ordering::SeqCst);
            }
            ctx.record.agent_end.ended("it has crashed");
            Err(DriverError::model_error("agent_ended", "it has crashed"))
        })
    })
}

/// A turn that ends, and leaves its own work sending updates until the session stops its queue.
fn own_work_driver(refused: Arc<AtomicUsize>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let refused = refused.clone();
        Box::pin(async move {
            ctx.record.updates.own_work_started().await?;
            let updates = ctx.record.updates.clone();
            tokio::spawn(async move {
                while updates.send(large_update()).await.is_ok() {
                    tokio::time::sleep(OWN_WORK_PACE).await;
                }
                refused.fetch_add(1, Ordering::SeqCst);
            });
            Ok(TurnOutcome::end_turn())
        })
    })
}

fn large_update() -> SessionUpdate {
    let text = TextContent::new("x".repeat(PAYLOAD_BYTES));
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(text)))
}

/// The updates of the session that carry a whole payload, which are the ones the driver sent.
fn large_updates(session: &WireSession) -> usize {
    session
        .client
        .session_updates(&session.id)
        .iter()
        .filter(|update| update.to_string().len() >= PAYLOAD_BYTES)
        .count()
}

/// The kinds of the `_evomix/problem` notices that the client has read.
fn problem_kinds(client: &WireClient) -> Vec<String> {
    client
        .notifications()
        .iter()
        .filter(|frame| frame["method"] == json!("_evomix/problem"))
        .filter_map(|frame| frame["params"]["kind"].as_str().map(str::to_owned))
        .collect()
}
