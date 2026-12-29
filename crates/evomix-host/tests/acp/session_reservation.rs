//! A session id is held from the start of its driver until the session is published or its close ends.

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::wire_frames::{error_code, error_session_id};
use crate::wire_session::{WireSession, text_prompt};

const LOADED: &str = "reserved-sess-1";

fn load_params(session_id: &str) -> Value {
    json!({"sessionId": session_id, "cwd": "/tmp", "mcpServers": []})
}

#[tokio::test]
async fn loading_an_open_session_is_refused_and_starts_no_second_driver() -> TestResult {
    let driver = MockDriver::new();
    let session = WireSession::start(driver.clone()).await?;

    let reply = session
        .client
        .call("session/load", load_params(&session.id))
        .await?;
    assert_eq!(error_code(&reply), Some(-32600), "{reply}");
    assert_eq!(error_session_id(&reply), Some(session.id.as_str()));
    assert!(
        lock(&driver.load_ids).is_empty(),
        "a refused load must not start a driver"
    );
    let still_open = session.prompt("still open").await?;
    assert_eq!(still_open["result"]["stopReason"], json!("end_turn"));

    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_second_load_while_the_first_is_starting_is_refused() -> TestResult {
    let driver = MockDriver::new();
    let session = WireSession::start(driver.clone()).await?;
    let release = driver.hold_startups();

    let first = session
        .client
        .start_call("session/load", load_params(LOADED))
        .await?;
    let second = session
        .client
        .call("session/load", load_params(LOADED))
        .await?;
    assert_eq!(error_code(&second), Some(-32600), "{second}");
    release.send_replace(true);

    let reply = first.wait().await?;
    assert_eq!(reply["result"], json!({}), "{reply}");
    assert_eq!(
        lock(&driver.load_ids).len(),
        1,
        "the refused load must not start a driver"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn closing_a_session_while_it_starts_refuses_the_start() -> TestResult {
    let driver = MockDriver::new();
    let session = WireSession::start(driver.clone()).await?;
    let release = driver.hold_startups();

    let pending = session
        .client
        .start_call("session/load", load_params(LOADED))
        .await?;
    let closed = session
        .client
        .call("session/close", json!({"sessionId": LOADED}))
        .await?;
    assert!(closed.get("error").is_none(), "{closed}");
    release.send_replace(true);

    let reply = pending.wait().await?;
    assert_eq!(
        error_code(&reply),
        Some(-32800),
        "a close during startup refuses the start: {reply}"
    );
    eventually(|| {
        driver
            .find_record(LOADED)
            .is_some_and(|record| record.close_count() == 1)
    })
    .await?;
    let next = session
        .client
        .call("session/prompt", text_prompt(LOADED, "after close"))
        .await?;
    assert_eq!(error_code(&next), Some(-32002), "{next}");

    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_start_for_an_id_that_is_closing_is_refused_until_the_close_ends() -> TestResult {
    let driver = MockDriver::new();
    let session = WireSession::start(driver.clone()).await?;
    let opened = session
        .client
        .call("session/load", load_params(LOADED))
        .await?;
    assert!(opened.get("error").is_none(), "{opened}");
    let record = driver
        .find_record(LOADED)
        .ok_or("the loaded session has no record")?;
    let release = record.hold_close();

    let closing = session
        .client
        .start_call("session/close", json!({"sessionId": LOADED}))
        .await?;
    eventually(|| record.close_count() == 1).await?;
    let refused = session
        .client
        .call("session/resume", load_params(LOADED))
        .await?;
    assert_eq!(
        error_code(&refused),
        Some(-32600),
        "an id whose close is running stays reserved: {refused}"
    );
    release.send_replace(true);

    let closed = closing.wait().await?;
    assert!(closed.get("error").is_none(), "{closed}");
    let reopened = session
        .client
        .call("session/resume", load_params(LOADED))
        .await?;
    assert!(reopened.get("error").is_none(), "{reopened}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn cancelling_a_start_that_has_not_finished_ends_it_at_once() -> TestResult {
    let driver = MockDriver::new();
    let session = WireSession::start(driver.clone()).await?;
    driver.hang_startup.store(true, Ordering::SeqCst);

    let pending = session
        .client
        .start_call("session/resume", load_params("s-cancel-start"))
        .await?;
    session
        .client
        .send_notification("$/cancel_request", json!({"requestId": pending.id()}))
        .await?;
    let reply = pending.wait_within(Duration::from_secs(2)).await?;
    assert_eq!(error_code(&reply), Some(-32800), "{reply}");
    session.client.shutdown_and_join().await??;
    Ok(())
}
