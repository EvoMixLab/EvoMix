use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::OutboundBudget;

impl OutboundBudget {
    fn queued(&self) -> usize {
        self.lock().queued
    }
}

/// Long enough for a task that could make progress to do so.
const SETTLE: Duration = Duration::from_millis(50);

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[tokio::test]
async fn accepted_bytes_count_against_the_queue_until_the_client_takes_them() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (mut client, server) = tokio::io::duplex(16);
    let (mut writer, drain) = budget.start_writer(server);
    writer.write_all(&[b'x'; 40]).await?;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(budget.queued(), 40, "the client has not read anything yet");
    let mut received = [0_u8; 40];
    client.read_exact(&mut received).await?;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(budget.queued(), 0);
    budget.finish_writer(drain, Duration::from_secs(5)).await;
    Ok(())
}

#[tokio::test]
async fn the_writer_accepts_only_what_fits_under_the_cap() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (_client, server) = tokio::io::duplex(16);
    let (mut writer, _drain) = budget.start_writer(server);
    let accepted = writer.write(&[b'x'; 150]).await?;
    assert_eq!(accepted, 100);
    Ok(())
}

#[tokio::test]
async fn a_producer_waits_while_the_queue_is_full_and_proceeds_once_the_client_reads() -> TestResult
{
    let budget = OutboundBudget::with_capacity(100);
    let (mut client, server) = tokio::io::duplex(16);
    let (mut writer, drain) = budget.start_writer(server);
    writer.write_all(&[b'x'; 100]).await?;
    let waiting = budget.clone();
    let producer = tokio::spawn(async move { waiting.wait_for_room().await });
    tokio::time::sleep(SETTLE).await;
    assert!(
        !producer.is_finished(),
        "a producer must wait while the queue is at its cap"
    );
    let mut received = [0_u8; 100];
    client.read_exact(&mut received).await?;
    assert!(producer.await?);
    budget.finish_writer(drain, Duration::from_secs(5)).await;
    Ok(())
}

#[tokio::test]
async fn a_producer_sees_that_the_writer_took_its_frame() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (mut client, server) = tokio::io::duplex(1024);
    let (mut writer, drain) = budget.start_writer(server);
    let mark = budget.accepted();
    let waiting = budget.clone();
    let producer = tokio::spawn(async move { waiting.wait_past(mark).await });
    tokio::time::sleep(SETTLE).await;
    assert!(!producer.is_finished(), "nothing has been accepted yet");
    writer.write_all(b"frame\n").await?;
    assert!(producer.await?);
    let mut received = [0_u8; 6];
    client.read_exact(&mut received).await?;
    budget.finish_writer(drain, Duration::from_secs(5)).await;
    Ok(())
}

#[tokio::test]
async fn the_incoming_stream_pauses_while_the_queue_is_full() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (mut output, server_output) = tokio::io::duplex(16);
    let (mut writer, _drain) = budget.start_writer(server_output);
    writer.write_all(&[b'x'; 100]).await?;
    let (mut client, server) = tokio::io::duplex(64);
    client.write_all(b"request\n").await?;
    let mut incoming = budget.gate(server);
    let mut buffer = [0_u8; 64];
    let parked = tokio::time::timeout(SETTLE, incoming.read(&mut buffer)).await;
    assert!(
        parked.is_err(),
        "reading must pause while the queue is at its cap"
    );
    let mut received = [0_u8; 100];
    output.read_exact(&mut received).await?;
    let count = tokio::time::timeout(SETTLE, incoming.read(&mut buffer)).await??;
    assert_eq!(&buffer[..count], b"request\n");
    Ok(())
}

#[tokio::test]
async fn closing_the_budget_releases_waiting_producers_and_the_reader() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (_output, server_output) = tokio::io::duplex(16);
    let (mut writer, _drain) = budget.start_writer(server_output);
    writer.write_all(&[b'x'; 100]).await?;
    let (mut client, server) = tokio::io::duplex(64);
    client.write_all(b"request\n").await?;
    let waiting = budget.clone();
    let producer = tokio::spawn(async move { waiting.wait_for_room().await });
    let mut incoming = budget.gate(server);
    let reader = tokio::spawn(async move {
        let mut buffer = [0_u8; 64];
        let count = incoming.read(&mut buffer).await?;
        Ok::<Vec<u8>, std::io::Error>(buffer[..count].to_vec())
    });
    tokio::time::sleep(SETTLE).await;
    budget.close();
    assert!(!producer.await?);
    assert_eq!(reader.await??, b"request\n");
    Ok(())
}

#[tokio::test]
async fn a_closed_budget_still_delivers_bytes_the_writer_already_accepted() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (mut client, server) = tokio::io::duplex(1024);
    let (mut writer, drain) = budget.start_writer(server);
    writer.write_all(b"last reply\n").await?;
    budget.close();
    budget.finish_writer(drain, Duration::from_secs(5)).await;
    let mut received = Vec::new();
    client.read_to_end(&mut received).await?;
    assert_eq!(received, b"last reply\n");
    Ok(())
}

#[tokio::test]
async fn a_client_that_disconnects_closes_the_budget() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (client, server) = tokio::io::duplex(16);
    drop(client);
    let (mut writer, drain) = budget.start_writer(server);
    writer.write_all(b"frame\n").await?;
    assert!(drain.await.is_ok(), "the writer stops at the broken pipe");
    assert!(!budget.wait_for_room().await);
    Ok(())
}

#[tokio::test]
async fn dropping_the_writer_closes_the_budget() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let (_client, server) = tokio::io::duplex(16);
    let (writer, _drain) = budget.start_writer(server);
    drop(writer);
    assert!(!budget.wait_for_room().await);
    Ok(())
}

#[tokio::test]
async fn finishing_the_writer_gives_up_on_a_client_that_never_reads() -> TestResult {
    let budget = OutboundBudget::with_capacity(1000);
    let (_client, server) = tokio::io::duplex(4);
    let (mut writer, drain) = budget.start_writer(server);
    writer.write_all(&[b'x'; 100]).await?;
    let started = tokio::time::Instant::now();
    budget.finish_writer(drain, Duration::from_millis(50)).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        budget.queued(),
        100,
        "nothing was taken, so nothing is released"
    );
    Ok(())
}
