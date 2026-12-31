//! A new session writes nothing of its own before its answer, and a start that fails writes none of what it queued.

use std::sync::Arc;

use evomix_host::acp::{BoxFuture, DriverError};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::notices::message_chunk;
use crate::wire_frames::{has_method, response_index, written_frames};
use crate::wire_harness::WireClient;

fn asking_capabilities() -> Value {
    json!({"_meta": {"evomix/problem": true, "evomix/messageTaken": true}})
}

fn new_session_params() -> Value {
    json!({"cwd": "/tmp", "mcpServers": []})
}

/// Queues two notices and an update during the start, in that order.
fn queue_three(record: Arc<MockSessionRecord>) -> BoxFuture<'static, Result<(), DriverError>> {
    Box::pin(async move {
        record
            .updates
            .problem("agent_ended", "the agent is gone")
            .await?;
        record
            .updates
            .mcp_server_failed("docs", "the server exited with status 1")
            .await?;
        record.updates.send(message_chunk("first")?).await?;
        Ok(())
    })
}

/// Queues a notice and then fails the start, so the notice must never reach the client.
fn fail_after_a_notice(
    record: Arc<MockSessionRecord>,
) -> BoxFuture<'static, Result<(), DriverError>> {
    Box::pin(async move {
        record
            .updates
            .problem("agent_ended", "the agent is gone")
            .await?;
        Err(DriverError::general("the start failed on purpose"))
    })
}

fn is_queued(frame: &Value) -> bool {
    has_method(frame, "_evomix/problem") || has_method(frame, "session/update")
}

/// The kind of each notice, or `update` for a session update, among the frames written after the answer.
fn labels_after(frames: &[Value], answered: usize) -> Vec<String> {
    frames[answered + 1..]
        .iter()
        .filter(|frame| is_queued(frame))
        .map(|frame| {
            if has_method(frame, "_evomix/problem") {
                frame["params"]["kind"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            } else {
                "update".to_owned()
            }
        })
        .collect()
}

#[tokio::test]
async fn a_new_session_writes_its_queue_after_its_answer_in_the_order_of_the_calls() -> TestResult {
    let driver = MockDriver::new();
    driver.on_create(queue_three);
    let client = WireClient::start(driver.clone());
    client
        .initialize_with(json!(1), asking_capabilities())
        .await?;
    let pending = client
        .start_call("session/new", new_session_params())
        .await?;
    let answer_id = pending.id();
    let answer = pending.wait().await?;
    assert!(answer.get("error").is_none(), "{answer}");
    eventually(|| {
        written_frames(&client)
            .is_ok_and(|frames| frames.iter().filter(|frame| is_queued(frame)).count() == 3)
    })
    .await?;

    let frames = written_frames(&client)?;
    let answered = response_index(&frames, &answer_id).ok_or("the answer was not written")?;
    assert!(
        frames[..answered].iter().all(|frame| !is_queued(frame)),
        "nothing queued is written before the answer: {frames:?}"
    );
    assert_eq!(
        labels_after(&frames, answered),
        ["agent_ended", "mcp_server_failed", "update"],
        "{frames:?}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_start_that_fails_writes_its_error_and_none_of_what_it_queued() -> TestResult {
    let driver = MockDriver::new();
    driver.on_create(fail_after_a_notice);
    let client = WireClient::start(driver.clone());
    client
        .initialize_with(json!(1), asking_capabilities())
        .await?;
    let reply = client.call("session/new", new_session_params()).await?;
    assert!(reply.get("error").is_some(), "{reply}");

    let frames = written_frames(&client)?;
    assert!(
        frames.iter().all(|frame| frame.get("method").is_none()),
        "a failed start writes no notification: {frames:?}"
    );
    let record = driver.record(0)?;
    assert!(
        record.updates.flush().await.is_err(),
        "the queue of the failed start has ended, so nothing stays behind"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
