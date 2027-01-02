//! Claude Code ends while its client reads nothing: the notice of the end still comes before the answer to the prompt.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use evomix_host::acp::{AcpServerConfig, DriverError};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncWriteExt, Lines};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::stalled_disconnect::{StalledClient, text_update};
use crate::wire_frames::has_method;
use crate::wire_harness::fast_config;

const DETAIL: &str = "Claude Code ended while its client read nothing";
/// More updates than the output and the update queue can hold, so sending waits for room that does not come.
const UPDATES: usize = 600;
const UPDATE_QUEUE: usize = 8;
/// Long enough that the server does not give up on the driver's answer to the cancel before the end.
const CANCEL_WAIT: Duration = Duration::from_secs(10);
/// The sending has stopped once the count of sent updates has not moved for this long.
const QUIET_WINDOW: Duration = Duration::from_millis(200);
/// Past the window that opens when Claude Code ends, so the client reads only after that window has closed.
const RESUME_AFTER: Duration = Duration::from_secs(8);
const READ_WINDOW: Duration = Duration::from_secs(20);
const CONNECTION_END_WINDOW: Duration = Duration::from_secs(10);

/// Cancelled, then ends once the updates have stopped going, so the end comes while the update queue is full.
fn driver_ending_behind_a_stalled_client(sent: Arc<AtomicUsize>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |mut ctx, _index, _blocks| {
        let updates = ctx.record.updates.clone();
        let sent = sent.clone();
        Box::pin(async move {
            let _ = ctx.cancel_rx.changed().await;
            let sending = sent.clone();
            tokio::spawn(async move {
                for index in 0..UPDATES {
                    if updates.send(text_update(index)).await.is_err() {
                        break;
                    }
                    sending.fetch_add(1, Ordering::SeqCst);
                }
            });
            wait_until_quiet(&sent).await;
            ctx.record.agent_end.ended(DETAIL);
            Err(DriverError::model_error("agent_ended", DETAIL))
        })
    })
}

/// Waits until the counter has stood still for a whole window after it has moved.
async fn wait_until_quiet(counter: &AtomicUsize) {
    let mut seen = None;
    loop {
        tokio::time::sleep(QUIET_WINDOW).await;
        let now = counter.load(Ordering::SeqCst);
        if now > 0 && seen == Some(now) {
            return;
        }
        seen = Some(now);
    }
}

/// Reads up to the answer to `id`, and returns the details of the agent_ended notices that came before it.
async fn read_until_answer<B: AsyncBufRead + Unpin>(
    lines: &mut Lines<B>,
    id: i64,
) -> TestResult<(Vec<Value>, Value)> {
    let mut ends = Vec::new();
    loop {
        let line = lines
            .next_line()
            .await?
            .ok_or("server closed the connection")?;
        let frame: Value = serde_json::from_str(&line)?;
        if frame["id"] == id {
            return Ok((ends, frame));
        }
        if has_method(&frame, "_evomix/problem") && frame["params"]["kind"] == json!("agent_ended")
        {
            ends.push(frame["params"]["detail"].clone());
        }
    }
}

/// The output and the update queue are full when Claude Code ends, and the client reads only after the window of the
/// end has closed. The notice must still come before the answer: it does not wait behind the updates in the queue.
#[tokio::test]
async fn an_end_behind_a_stalled_client_is_said_before_the_answer() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let config = AcpServerConfig {
        update_queue_capacity: UPDATE_QUEUE,
        cancel_fallback: CANCEL_WAIT,
        ..fast_config()
    };
    let asks = json!({"_meta": {"evomix/problem": true}});
    let driver = driver_ending_behind_a_stalled_client(sent);
    let StalledClient {
        serving,
        mut lines,
        mut client_write,
        session_id,
    } = StalledClient::with_prompt_config(driver.clone(), asks, config).await?;
    // The cancel has to find the prompt running: one that has not started yet is answered without its driver.
    let record = driver.record(0)?;
    eventually(|| record.prompt_count() == 1).await?;
    let cancel = json!({
        "jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session_id},
    });
    client_write
        .write_all(format!("{cancel}\n").as_bytes())
        .await?;

    tokio::time::sleep(RESUME_AFTER).await;
    let (ends, answer) = tokio::time::timeout(READ_WINDOW, read_until_answer(&mut lines, 3))
        .await
        .map_err(|_| "the answer to the prompt never came")??;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );
    assert_eq!(
        ends,
        vec![json!(DETAIL)],
        "the end was not said before the answer: {answer}"
    );

    drop(lines);
    client_write.shutdown().await?;
    let served = tokio::time::timeout(CONNECTION_END_WINDOW, serving)
        .await
        .map_err(|_| "the connection kept waiting for a client that reads nothing")?;
    let _serve_result = served.map_err(|error| format!("server task panicked: {error}"))?;
    Ok(())
}
