//! A client that stops reading must not let the adapter queue frames without bound.

use std::future::Future;
use std::io;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};
use evomix_host::acp::{AcpServer, AcpServerConfig, TurnOutcome};
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines, ReadBuf,
};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_harness::fast_config;

/// Updates the driver tries to send while the client reads nothing.
const UPDATES: usize = 600;
/// Text size of one update; all the updates together are larger than the outbound budget.
const PAYLOAD_BYTES: usize = 20 * 1024;
/// Must equal `OUTBOUND_BYTE_BUDGET` in `src/acp/outbound_budget.rs`, which this crate cannot import.
const OUTBOUND_BUDGET_BYTES: usize = 8 * 1024 * 1024;
const UPDATE_QUEUE: usize = 8;
/// Each request is refused with a reply that echoes its session id, so the replies grow with the requests.
const REQUESTS: usize = 2600;
const SESSION_ID_BYTES: usize = 4 * 1024;
/// Large enough that the server can only read this request by reading past the stall.
const PADDING_BYTES: usize = 64 * 1024;
/// How long the stalled server gets to read a small request; an unstalled reader finishes well within it.
const STALL_WINDOW: Duration = Duration::from_millis(300);
/// Long enough that a server still making progress is seen to move between two checks.
const PLATEAU_WINDOW: Duration = Duration::from_secs(1);

#[tokio::test]
async fn stalled_client_bounds_queued_updates_and_still_gets_every_one_in_order() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let config = AcpServerConfig {
        update_queue_capacity: UPDATE_QUEUE,
        ..fast_config()
    };
    // The client's receive side is a small pipe that nothing reads until the stall ends.
    let (client_end, server_end) = tokio::io::duplex(4 * 1024);
    let (server_read, server_write) = tokio::io::split(server_end);
    let server = AcpServer::new(update_driver(sent.clone()), config);
    tokio::spawn(async move { server.serve(server_read, server_write).await });
    let (client_read, mut client_write) = tokio::io::split(client_end);
    let mut lines = BufReader::new(client_read).lines();
    start_prompt(&mut client_write, &mut lines).await?;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_budget_held(sent.load(Ordering::SeqCst));

    let (texts, prompt_reply) = read_past_stall(&mut client_write, &mut lines).await?;
    assert_eq!(prompt_reply["result"]["stopReason"], json!("end_turn"));
    assert_eq!(texts.len(), UPDATES);
    assert_in_order(&texts);
    Ok(())
}

/// A driver whose one prompt sends `UPDATES` text chunks and counts the ones the server accepted.
fn update_driver(sent: Arc<AtomicUsize>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let updates = ctx.record.updates.clone();
        let sent = sent.clone();
        Box::pin(async move {
            for index in 0..UPDATES {
                updates.send(text_update(index)).await?;
                sent.fetch_add(1, Ordering::SeqCst);
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

/// Initializes, opens a session and starts the prompt whose updates the client does not read.
async fn start_prompt<W, B>(client_write: &mut W, lines: &mut Lines<B>) -> TestResult
where
    W: AsyncWrite + Unpin,
    B: AsyncBufRead + Unpin,
{
    send(
        client_write,
        1,
        "initialize",
        json!({"protocolVersion": 1, "clientCapabilities": {}}),
    )
    .await?;
    response_to(lines, 1).await?;
    send(
        client_write,
        2,
        "session/new",
        json!({"cwd": "/tmp", "mcpServers": []}),
    )
    .await?;
    let session = response_to(lines, 2).await?;
    let session_id = session["result"]["sessionId"].clone();
    send(
        client_write,
        3,
        "session/prompt",
        json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "go"}]}),
    )
    .await?;
    Ok(())
}

/// Only what the budget holds, plus the update queue, may reach a client that is not reading.
fn assert_budget_held(while_stalled: usize) {
    let budget_frames = OUTBOUND_BUDGET_BYTES / PAYLOAD_BYTES;
    assert!(
        while_stalled <= budget_frames + UPDATE_QUEUE + 4,
        "driver got {while_stalled} of {UPDATES} updates through while the client was stalled"
    );
}

/// Writes a request too large to read past the stall, checks it does not finish while stalled, then collects
/// the updates and the prompt reply once the client reads again.
async fn read_past_stall<W, B>(
    client_write: &mut W,
    lines: &mut Lines<B>,
) -> TestResult<(Vec<String>, Value)>
where
    W: AsyncWrite + Unpin,
    B: AsyncBufRead + Unpin,
{
    // While the budget is full the server must not read a new request, so this write cannot finish.
    let padding = json!({
        "jsonrpc": "2.0",
        "method": "noop/padding",
        "params": {"padding": "p".repeat(PADDING_BYTES)},
    });
    let mut padded = pin!(async {
        client_write
            .write_all(format!("{padding}\n").as_bytes())
            .await
    });
    assert!(
        tokio::time::timeout(STALL_WINDOW, padded.as_mut())
            .await
            .is_err(),
        "the server read a new request while its outbound budget was full"
    );

    let (written, collected) = tokio::join!(
        padded,
        tokio::time::timeout(Duration::from_secs(20), collect_until_reply(lines, 3))
    );
    written?;
    let collected = collected??;
    Ok(collected)
}

fn assert_in_order(texts: &[String]) {
    for (index, text) in texts.iter().enumerate() {
        assert!(
            text.starts_with(&format!("chunk-{index}:")),
            "update {index} arrived out of order"
        );
    }
}

#[tokio::test]
async fn stalled_client_bounds_error_replies_too() -> TestResult {
    let (client_end, server_end) = tokio::io::duplex(4 * 1024);
    let (server_read, server_write) = tokio::io::split(server_end);
    let read_bytes = Arc::new(AtomicUsize::new(0));
    let counted = CountingReader {
        inner: server_read,
        bytes: read_bytes.clone(),
    };
    let server = AcpServer::new(MockDriver::new(), fast_config());
    tokio::spawn(async move { server.serve(counted, server_write).await });
    let (client_read, mut client_write) = tokio::io::split(client_end);
    let mut lines = BufReader::new(client_read).lines();
    send(
        &mut client_write,
        1,
        "initialize",
        json!({"protocolVersion": 1, "clientCapabilities": {}}),
    )
    .await?;
    response_to(&mut lines, 1).await?;

    // Every prompt names an unknown session, so each is answered at once with an error reply.
    let session_id = "s".repeat(SESSION_ID_BYTES);
    let mut requests = pin!(async {
        for id in 2_i64..(2 + REQUESTS as i64) {
            send(
                &mut client_write,
                id,
                "session/prompt",
                json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "go"}]}),
            )
            .await?;
        }
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    });
    let read_while_stalled = tokio::time::timeout(
        Duration::from_secs(30),
        read_until_plateau(requests.as_mut(), &read_bytes),
    )
    .await??
    .ok_or("the server read every request while the client was stalled")?;
    assert!(
        read_while_stalled < REQUESTS * SESSION_ID_BYTES,
        "the server read {read_while_stalled} request bytes while the client was stalled"
    );

    let (written, replies) = tokio::join!(
        requests,
        tokio::time::timeout(
            Duration::from_secs(20),
            read_error_replies(&mut lines, REQUESTS)
        )
    );
    written?;
    assert_eq!(replies??, REQUESTS);
    Ok(())
}

/// Runs the writer until the server stops reading, then returns the request bytes read so far.
/// `None` means the writer finished first, so nothing stopped the server from reading.
async fn read_until_plateau<F>(
    mut writer: Pin<&mut F>,
    read_bytes: &AtomicUsize,
) -> TestResult<Option<usize>>
where
    F: Future<Output = TestResult>,
{
    let mut previous = usize::MAX;
    loop {
        if let Ok(finished) = tokio::time::timeout(PLATEAU_WINDOW, writer.as_mut()).await {
            finished?;
            return Ok(None);
        }
        let now = read_bytes.load(Ordering::SeqCst);
        if now == previous {
            return Ok(Some(now));
        }
        previous = now;
    }
}

/// Counts the bytes the server reads from the client, so a test can see when reading stops.
struct CountingReader<R> {
    inner: R,
    bytes: Arc<AtomicUsize>,
}

impl<R: AsyncRead + Unpin> AsyncRead for CountingReader<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let poll = Pin::new(&mut this.inner).poll_read(cx, buf);
        this.bytes
            .fetch_add(buf.filled().len() - before, Ordering::SeqCst);
        poll
    }
}

fn text_update(index: usize) -> SessionUpdate {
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
        let message = next_message(lines).await?;
        if message["id"] == id {
            return Ok(message);
        }
    }
}

async fn collect_until_reply<B: AsyncBufRead + Unpin>(
    lines: &mut Lines<B>,
    id: i64,
) -> TestResult<(Vec<String>, Value)> {
    let mut texts = Vec::new();
    loop {
        let message = next_message(lines).await?;
        if message["method"] == "session/update" {
            let text = message["params"]["update"]["content"]["text"]
                .as_str()
                .ok_or("session update without text")?;
            texts.push(text.to_owned());
        } else if message["id"] == id {
            return Ok((texts, message));
        }
    }
}

async fn read_error_replies<B: AsyncBufRead + Unpin>(
    lines: &mut Lines<B>,
    count: usize,
) -> TestResult<usize> {
    for _ in 0..count {
        let message = next_message(lines).await?;
        if message.get("error").is_none() {
            return Err(format!("expected an error reply, got {message}").into());
        }
    }
    Ok(count)
}

async fn next_message<B: AsyncBufRead + Unpin>(lines: &mut Lines<B>) -> TestResult<Value> {
    let line = lines
        .next_line()
        .await?
        .ok_or("server closed the connection")?;
    Ok(serde_json::from_str(&line)?)
}
