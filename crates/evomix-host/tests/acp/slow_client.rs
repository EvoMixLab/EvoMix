//! A client that stops reading must not let the adapter queue session updates without bound.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};
use evomix_host::acp::{AcpServer, AcpServerConfig, TurnOutcome};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader, Lines};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_harness::fast_config;

/// Updates the driver tries to send while the client reads nothing.
const UPDATES: usize = 600;
/// Updates the adapter may hold while stalled: the update channel and the outbound budget hold 8 each,
/// and the 4 KiB pipe takes roughly 20 more frames.
const STALLED_LIMIT: usize = 128;
const UPDATE_QUEUE: usize = 8;

#[tokio::test]
async fn stalled_client_bounds_queued_updates_and_still_gets_every_one_in_order() -> TestResult {
    let sent = Arc::new(AtomicUsize::new(0));
    let driver_sent = sent.clone();
    let driver = MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let updates = ctx.record.updates.clone();
        let sent = driver_sent.clone();
        Box::pin(async move {
            for index in 0..UPDATES {
                updates.send(text_update(&format!("chunk-{index}"))).await?;
                sent.fetch_add(1, Ordering::SeqCst);
            }
            Ok(TurnOutcome::end_turn())
        })
    });
    let config = AcpServerConfig {
        update_queue_capacity: UPDATE_QUEUE,
        ..fast_config()
    };

    // The client's receive side is a small pipe that nothing reads until the stall ends.
    let (client_end, server_end) = tokio::io::duplex(4 * 1024);
    let (server_read, server_write) = tokio::io::split(server_end);
    let server = AcpServer::new(driver, config);
    tokio::spawn(async move { server.serve(server_read, server_write).await });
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
    send(
        &mut client_write,
        2,
        "session/new",
        json!({"cwd": "/tmp", "mcpServers": []}),
    )
    .await?;
    let session = response_to(&mut lines, 2).await?;
    let session_id = session["result"]["sessionId"].clone();
    send(
        &mut client_write,
        3,
        "session/prompt",
        json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "go"}]}),
    )
    .await?;

    tokio::time::sleep(Duration::from_millis(500)).await;
    let while_stalled = sent.load(Ordering::SeqCst);
    assert!(
        while_stalled <= STALLED_LIMIT,
        "driver got {while_stalled} of {UPDATES} updates through while the client was stalled"
    );

    let (texts, prompt_reply) =
        tokio::time::timeout(Duration::from_secs(20), collect_until_reply(&mut lines, 3)).await??;
    assert_eq!(prompt_reply["result"]["stopReason"], json!("end_turn"));
    let expected: Vec<String> = (0..UPDATES).map(|index| format!("chunk-{index}")).collect();
    assert_eq!(texts, expected);
    Ok(())
}

fn text_update(text: &str) -> SessionUpdate {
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

async fn next_message<B: AsyncBufRead + Unpin>(lines: &mut Lines<B>) -> TestResult<Value> {
    let line = lines
        .next_line()
        .await?
        .ok_or("server closed the connection")?;
    Ok(serde_json::from_str(&line)?)
}
