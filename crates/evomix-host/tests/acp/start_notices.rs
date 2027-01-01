//! A new session writes nothing of its own before its answer, and a start that ends early leaves nothing behind.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::{BoxFuture, DriverError};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::notices::message_chunk;
use crate::wire_frames::{error_code, has_method, response_index, written_frames};
use crate::wire_harness::WireClient;
use crate::wire_session::text_prompt;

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

/// Asks in a task of its own, and gives a question that does not wait the time to overtake the answer.
fn ask_during_create(
    record: Arc<MockSessionRecord>,
) -> BoxFuture<'static, Result<(), DriverError>> {
    Box::pin(async move {
        tokio::spawn(async move {
            if let Ok(mut question) = record.terminal_questions.ask().await {
                question.answer().await;
            }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        Ok(())
    })
}

#[tokio::test]
async fn a_question_asked_during_a_start_is_sent_after_the_answer() -> TestResult {
    let driver = MockDriver::new();
    driver.on_create(ask_during_create);
    let client = WireClient::start(driver.clone());
    client.initialize().await?;
    let pending = client
        .start_call("session/new", new_session_params())
        .await?;
    let answer_id = pending.id();
    let answer = pending.wait().await?;
    assert!(answer.get("error").is_none(), "{answer}");
    client.next_permission_request().await?;

    let frames = written_frames(&client)?;
    let answered = response_index(&frames, &answer_id).ok_or("the answer was not written")?;
    let asked = frames
        .iter()
        .position(|frame| has_method(frame, "session/request_permission"))
        .ok_or("the question was not written")?;
    assert!(answered < asked, "{frames:?}");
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

/// Queues one notice during the start.
fn queue_one_notice(record: Arc<MockSessionRecord>) -> BoxFuture<'static, Result<(), DriverError>> {
    Box::pin(async move {
        record
            .updates
            .mcp_server_failed("docs", "the server exited with status 1")
            .await
    })
}

/// Queues one notice once `gate` opens, so the test can end the connection while the start waits.
fn queue_when_opened(
    gate: watch::Receiver<bool>,
) -> impl Fn(Arc<MockSessionRecord>) -> BoxFuture<'static, Result<(), DriverError>> + Send + Sync + 'static
{
    move |record| {
        let mut gate = gate.clone();
        Box::pin(async move {
            let _ = gate.wait_for(|opened| *opened).await;
            record
                .updates
                .mcp_server_failed("docs", "the server exited with status 1")
                .await
        })
    }
}

/// Flushes the queue inside `create_session`, which waits for an answer that waits for `create_session`.
fn flush_during_create(
    record: Arc<MockSessionRecord>,
) -> BoxFuture<'static, Result<(), DriverError>> {
    Box::pin(async move { record.updates.flush().await })
}

#[tokio::test]
async fn a_session_that_ends_during_its_start_still_writes_its_queue_after_the_answer() -> TestResult
{
    let driver = MockDriver::new();
    driver.end_on_start("Claude Code exited during its start");
    driver.on_create(queue_one_notice);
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
    let session_id = answer["result"]["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    eventually(|| {
        written_frames(&client).is_ok_and(|frames| {
            frames
                .iter()
                .any(|frame| has_method(frame, "_evomix/problem"))
        })
    })
    .await?;

    let frames = written_frames(&client)?;
    let answered = response_index(&frames, &answer_id).ok_or("the answer was not written")?;
    assert_eq!(
        labels_after(&frames, answered),
        ["mcp_server_failed"],
        "{frames:?}"
    );
    // The end closed the session, so its next prompt is refused with the end and does not run.
    let refused = client
        .call("session/prompt", text_prompt(&session_id, "after the end"))
        .await?;
    assert_eq!(error_code(&refused), Some(-32002), "{refused}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_connection_that_closes_during_a_start_leaves_its_queue_ended() -> TestResult {
    let (release, gate) = watch::channel(false);
    let driver = MockDriver::new();
    driver.on_create(queue_when_opened(gate));
    let client = WireClient::start(driver.clone());
    client
        .initialize_with(json!(1), asking_capabilities())
        .await?;
    let _pending = client
        .start_call("session/new", new_session_params())
        .await?;
    eventually(|| driver.count() == 1).await?;
    let record = driver.record(0)?;
    // The connection ends while the driver still holds its start.
    client.shutdown_and_join().await??;
    release.send_replace(true);

    eventually(|| record.session_dropped()).await?;
    assert_eq!(
        record.close_count(),
        0,
        "the start stopped before the driver answered, so there was no session to close"
    );
    assert!(
        record.updates.flush().await.is_err(),
        "the queue of a start whose connection closed has ended"
    );
    Ok(())
}

#[tokio::test]
async fn a_flush_inside_create_session_ends_at_the_readiness_timeout() -> TestResult {
    let driver = MockDriver::new();
    driver.on_create(flush_during_create);
    let client = WireClient::start(driver.clone());
    client
        .initialize_with(json!(1), asking_capabilities())
        .await?;
    let pending = client
        .start_call("session/new", new_session_params())
        .await?;
    let reply = pending.wait_within(Duration::from_secs(10)).await?;
    assert_eq!(
        reply["error"]["data"]["kind"],
        json!("startup_timeout"),
        "the start ends instead of waiting for its own answer: {reply}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
