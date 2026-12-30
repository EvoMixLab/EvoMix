use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{FRAME_OVERHEAD_BYTES, OutboundBudget, frame_cost};

/// Long enough for a task that could make progress to do so.
const SETTLE: Duration = Duration::from_millis(50);

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[tokio::test]
async fn a_frame_is_released_only_when_its_newline_is_written() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    budget.charge_now(60);
    let mut writer = budget.meter(tokio::io::sink());
    writer.write_all(b"{\"partial\":").await?;
    assert_eq!(budget.outstanding(), 60);
    writer.write_all(b"1}\n").await?;
    assert_eq!(budget.outstanding(), 0);
    Ok(())
}

#[tokio::test]
async fn queued_frames_are_released_in_the_order_they_were_charged() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    budget.charge_now(60);
    budget.charge_now(30);
    let mut writer = budget.meter(tokio::io::sink());
    writer.write_all(b"first\n").await?;
    assert_eq!(budget.outstanding(), 30);
    writer.write_all(b"second\n").await?;
    assert_eq!(budget.outstanding(), 0);
    Ok(())
}

#[tokio::test]
async fn a_producer_waits_while_the_budget_is_full_and_proceeds_after_a_write() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    assert_eq!(budget.reserve(100).await, Some(()));
    let waiting = budget.clone();
    let producer = tokio::spawn(async move { waiting.reserve(50).await });
    tokio::time::sleep(SETTLE).await;
    assert!(
        !producer.is_finished(),
        "a producer must wait while the total is at the cap"
    );
    // Held, not temporary: dropping the writer closes the budget and would release the producer.
    let mut writer = budget.meter(tokio::io::sink());
    writer.write_all(b"frame\n").await?;
    assert_eq!(producer.await?, Some(()));
    Ok(())
}

#[tokio::test]
async fn a_frame_larger_than_the_cap_is_admitted_while_there_is_room() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    assert_eq!(budget.reserve(500).await, Some(()));
    let waiting = budget.clone();
    let producer = tokio::spawn(async move { waiting.reserve(1).await });
    tokio::time::sleep(SETTLE).await;
    assert!(
        !producer.is_finished(),
        "nothing may queue behind an oversized frame"
    );
    let mut writer = budget.meter(tokio::io::sink());
    writer.write_all(b"big\n").await?;
    assert_eq!(producer.await?, Some(()));
    Ok(())
}

#[tokio::test]
async fn the_incoming_stream_is_not_read_while_the_budget_is_over_its_cap() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    budget.charge_now(150);
    let (mut client, server) = tokio::io::duplex(64);
    client.write_all(b"request\n").await?;
    let mut incoming = budget.gate(server);
    let mut buffer = [0_u8; 64];
    let parked = tokio::time::timeout(SETTLE, incoming.read(&mut buffer)).await;
    assert!(
        parked.is_err(),
        "the reader must wait while the budget is over its cap"
    );
    let mut writer = budget.meter(tokio::io::sink());
    writer.write_all(b"sent\n").await?;
    let count = tokio::time::timeout(SETTLE, incoming.read(&mut buffer)).await??;
    assert_eq!(&buffer[..count], b"request\n");
    Ok(())
}

#[tokio::test]
async fn the_incoming_stream_pauses_as_soon_as_the_budget_reaches_its_cap() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    budget.charge_now(100);
    let (mut client, server) = tokio::io::duplex(64);
    client.write_all(b"request\n").await?;
    let mut incoming = budget.gate(server);
    let mut buffer = [0_u8; 64];
    let parked = tokio::time::timeout(SETTLE, incoming.read(&mut buffer)).await;
    assert!(
        parked.is_err(),
        "reading must pause once producers have to wait"
    );
    Ok(())
}

#[tokio::test]
async fn closing_the_budget_releases_waiting_producers_and_the_reader() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    budget.charge_now(150);
    let waiting = budget.clone();
    let producer = tokio::spawn(async move { waiting.reserve(1).await });
    let (mut client, server) = tokio::io::duplex(64);
    client.write_all(b"request\n").await?;
    let mut incoming = budget.gate(server);
    let reader = tokio::spawn(async move {
        let mut buffer = [0_u8; 64];
        let count = incoming.read(&mut buffer).await?;
        Ok::<Vec<u8>, std::io::Error>(buffer[..count].to_vec())
    });
    tokio::time::sleep(SETTLE).await;
    budget.close();
    assert_eq!(producer.await?, None);
    assert_eq!(reader.await??, b"request\n");
    Ok(())
}

#[tokio::test]
async fn a_write_with_nothing_charged_leaves_the_budget_empty() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    let mut writer = budget.meter(tokio::io::sink());
    writer.write_all(b"parse error\n").await?;
    assert_eq!(budget.outstanding(), 0);
    assert_eq!(budget.reserve(100).await, Some(()));
    Ok(())
}

#[test]
fn a_frame_costs_its_encoded_size_plus_overhead() -> TestResult {
    let value = json!({"update": "chunk"});
    let encoded = serde_json::to_vec(&value)?;
    assert_eq!(frame_cost(&value), encoded.len() + FRAME_OVERHEAD_BYTES);
    Ok(())
}

#[test]
fn a_value_that_cannot_be_encoded_costs_nothing() {
    let unencodable: BTreeMap<(u8, u8), u8> = BTreeMap::from([((1, 2), 3)]);
    assert_eq!(frame_cost(&unencodable), 0);
}

#[tokio::test]
async fn an_unencodable_charge_is_never_queued() -> TestResult {
    let budget = OutboundBudget::with_capacity(100);
    budget.charge_now(0);
    budget.charge_now(40);
    let mut writer = budget.meter(tokio::io::sink());
    writer.write_all(b"frame\n").await?;
    assert_eq!(budget.outstanding(), 0);
    Ok(())
}
