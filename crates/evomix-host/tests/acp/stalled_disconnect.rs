//! A client that stops reading and then disconnects must release every wait the server holds for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};
use evomix_host::acp::{AcpServer, AcpServerConfig, TurnOutcome};
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream, Lines,
    ReadHalf, WriteHalf,
};
use tokio::task::JoinHandle;

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::wire_harness::fast_config;

/// More updates than the outbound budget can hold, so the turn has to wait for room that never comes.
const UPDATES: usize = 600;
const PAYLOAD_BYTES: usize = 20 * 1024;
/// About 2 MiB, well inside the outbound budget, so the server reads the client's end while it still has room.
const EARLY_UPDATES: usize = 100;
const UPDATE_QUEUE: usize = 8;
/// Long enough for a waiting turn to be seen not finishing.
const STALL: Duration = Duration::from_millis(500);
/// How long the server gets to notice the disconnect and let the turn go on.
const RELEASE_WINDOW: Duration = Duration::from_secs(5);
/// Far longer than the window below, so a server that waits for the whole close deadline misses the window.
const LONG_CLOSE_DEADLINE: Duration = Duration::from_secs(30);
/// The last output of a connection end waits at most 5 seconds, so it ends inside this window, and a wait for the
/// close deadline does not.
const CONNECTION_END_WINDOW: Duration = Duration::from_secs(10);

#[tokio::test]
async fn a_stalled_client_that_disconnects_releases_its_turn_and_the_server() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicBool::new(false));
    let driver = driver_sending_updates(sent.clone(), finished.clone());
    let StalledClient {
        serving,
        lines,
        client_write,
        ..
    } = StalledClient::with_prompt(driver, json!({})).await?;

    // The client reads nothing, so the turn is stuck: its updates cannot leave and its flush cannot finish.
    tokio::time::sleep(STALL).await;
    assert!(
        !finished.load(Ordering::SeqCst),
        "the turn finished while the client was stalled"
    );
    assert!(
        sent.load(Ordering::SeqCst) < UPDATES,
        "every update left while the client was stalled"
    );

    drop(lines);
    drop(client_write);

    tokio::time::timeout(RELEASE_WINDOW, async {
        while !finished.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .map_err(|_| "the turn kept waiting after the client disconnected")?;

    // serve ends with Ok when EOF is seen first and with the transport error when a write fails first, so its value is not asserted.
    let served = tokio::time::timeout(RELEASE_WINDOW, serving)
        .await
        .map_err(|_| "the server kept running after the client disconnected")?;
    let _serve_result = served.map_err(|error| format!("server task panicked: {error}"))?;
    Ok(())
}

/// Once the client has closed its input, the last output waits at most 5 seconds for a client that reads nothing,
/// not for the whole close deadline. The client reads one update and then stops, so the rest of the turn's output
/// is still queued on the server when the input ends.
#[tokio::test]
async fn a_client_that_closes_its_input_and_reads_nothing_ends_the_connection_in_time() -> TestResult
{
    let config = AcpServerConfig {
        update_queue_capacity: UPDATE_QUEUE,
        close_deadline: LONG_CLOSE_DEADLINE,
        ..fast_config()
    };
    let StalledClient {
        serving,
        mut lines,
        mut client_write,
        ..
    } = StalledClient::with_prompt_config(driver_sending_early_updates(), json!({}), config)
        .await?;
    let first = lines
        .next_line()
        .await?
        .ok_or("the server sent no update")?;
    assert!(first.contains("session/update"), "{first}");
    client_write.shutdown().await?;
    let served = tokio::time::timeout(CONNECTION_END_WINDOW, serving)
        .await
        .map_err(|_| "the connection kept waiting for a client that reads nothing")?;
    let _serve_result = served.map_err(|error| format!("server task panicked: {error}"))?;
    drop(lines);
    Ok(())
}

/// A turn that sends a few updates, then stops when the connection end cancels it, so that only the output wait is left.
fn driver_sending_early_updates() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        let updates = ctx.record.updates.clone();
        let mut cancel_rx = ctx.cancel_rx.clone();
        Box::pin(async move {
            for index in 0..EARLY_UPDATES {
                updates.send(text_update(index)).await?;
            }
            let _ = cancel_rx.changed().await;
            Ok(TurnOutcome::cancelled())
        })
    })
}

/// The driver gets stuck behind the client once it is cancelled. Its end must not wait for that client as well.
#[tokio::test]
async fn a_driver_that_ignores_cancel_is_closed_while_the_client_reads_nothing() -> TestResult {
    let driver = driver_flooding_after_cancel();
    let asks = json!({"_meta": {"evomix/problem": true}});
    let mut client = StalledClient::with_prompt(driver.clone(), asks).await?;
    let record = driver.record(0)?;
    eventually(|| record.prompt_count() == 1).await?;
    let cancel = json!({
        "jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": client.session_id},
    });
    client
        .client_write
        .write_all(format!("{cancel}\n").as_bytes())
        .await?;

    tokio::time::timeout(RELEASE_WINDOW, async {
        while record.close_count() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .map_err(|_| "the driver kept running because the client reads nothing")?;
    Ok(())
}

/// The server reads nothing while its output is full, so the output may only fill up after the cancel has arrived.
fn driver_flooding_after_cancel() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        let updates = ctx.record.updates.clone();
        let mut cancel_rx = ctx.cancel_rx.clone();
        Box::pin(async move {
            let _ = cancel_rx.changed().await;
            for index in 0..UPDATES {
                updates.send(text_update(index)).await?;
            }
            std::future::pending().await
        })
    })
}

/// The flush may fail once the forwarder has stopped; what matters is that it returns.
fn driver_sending_updates(sent: Arc<AtomicUsize>, finished: Arc<AtomicBool>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let updates = ctx.record.updates.clone();
        let sent = sent.clone();
        let finished = finished.clone();
        Box::pin(async move {
            for index in 0..UPDATES {
                if updates.send(text_update(index)).await.is_err() {
                    break;
                }
                sent.fetch_add(1, Ordering::SeqCst);
            }
            let _ = updates.flush().await;
            finished.store(true, Ordering::SeqCst);
            Ok(TurnOutcome::end_turn())
        })
    })
}

/// A client that has sent a prompt and reads nothing from then on.
pub(crate) struct StalledClient {
    pub(crate) serving: JoinHandle<agent_client_protocol::Result<()>>,
    pub(crate) lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    pub(crate) client_write: WriteHalf<DuplexStream>,
    pub(crate) session_id: Value,
}

impl StalledClient {
    async fn with_prompt(driver: Arc<MockDriver>, capabilities: Value) -> TestResult<Self> {
        let config = AcpServerConfig {
            update_queue_capacity: UPDATE_QUEUE,
            ..fast_config()
        };
        Self::with_prompt_config(driver, capabilities, config).await
    }

    pub(crate) async fn with_prompt_config(
        driver: Arc<MockDriver>,
        capabilities: Value,
        config: AcpServerConfig,
    ) -> TestResult<Self> {
        let (client_end, server_end) = tokio::io::duplex(4 * 1024);
        let (server_read, server_write) = tokio::io::split(server_end);
        let server = AcpServer::new(driver, config);
        let serving = tokio::spawn(async move { server.serve(server_read, server_write).await });
        let (client_read, mut client_write) = tokio::io::split(client_end);
        let mut lines = BufReader::new(client_read).lines();

        let initialize = json!({"protocolVersion": 1, "clientCapabilities": capabilities});
        send(&mut client_write, 1, "initialize", initialize).await?;
        response_to(&mut lines, 1).await?;
        let new_session = json!({"cwd": "/tmp", "mcpServers": []});
        send(&mut client_write, 2, "session/new", new_session).await?;
        let session = response_to(&mut lines, 2).await?;
        let session_id = session["result"]["sessionId"].clone();
        let prompt = json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "go"}]});
        send(&mut client_write, 3, "session/prompt", prompt).await?;
        Ok(Self {
            serving,
            lines,
            client_write,
            session_id,
        })
    }
}

pub(crate) fn text_update(index: usize) -> SessionUpdate {
    let text = format!("chunk-{index}:{}", "x".repeat(PAYLOAD_BYTES));
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        text,
    ))))
}

async fn send<W: AsyncWrite + Unpin>(
    writer: &mut W,
    id: i64,
    method: &str,
    params: Value,
) -> TestResult {
    let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    writer.write_all(format!("{request}\n").as_bytes()).await?;
    Ok(())
}

async fn response_to<B: AsyncBufRead + Unpin>(lines: &mut Lines<B>, id: i64) -> TestResult<Value> {
    loop {
        let line = lines
            .next_line()
            .await?
            .ok_or("server closed the connection")?;
        let message: Value = serde_json::from_str(&line)?;
        if message["id"] == id {
            return Ok(message);
        }
    }
}
