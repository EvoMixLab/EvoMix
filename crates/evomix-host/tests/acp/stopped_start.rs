//! A start that is stopped keeps its session id held until its program has ended, so a second program cannot write
//! into the same conversation while the first one still runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use evomix_host::acp::{BoxFuture, DriverError};
use serde_json::json;

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::wire_frames::error_code;
use crate::wire_session::WireSession;

/// The first start waits inside `create_session`, after its session is built, so the client can cancel it while its
/// program runs. Later starts answer at once.
fn first_start_waits()
-> impl Fn(Arc<MockSessionRecord>) -> BoxFuture<'static, Result<(), DriverError>> + Send + Sync + 'static
{
    let first = Arc::new(AtomicBool::new(true));
    move |_record| -> BoxFuture<'static, Result<(), DriverError>> {
        if first.swap(false, Ordering::SeqCst) {
            Box::pin(std::future::pending::<Result<(), DriverError>>())
        } else {
            Box::pin(async { Ok::<(), DriverError>(()) })
        }
    }
}

#[tokio::test]
async fn a_cancelled_start_keeps_its_session_id_until_its_program_has_ended() -> TestResult {
    let driver = MockDriver::new();
    // Opening the wire session creates a session of its own, so the create installed here is the next one.
    let session = WireSession::start(driver.clone()).await?;
    driver.on_create(first_start_waits());
    let opened = driver.count();
    let pending = session
        .client
        .start_call("session/new", json!({"cwd": "/tmp", "mcpServers": []}))
        .await?;
    eventually(|| driver.count() == opened + 1).await?;
    let record = driver.record(opened)?;
    let resume = json!({
        "sessionId": record.session_id.0.to_string(),
        "cwd": "/tmp",
        "mcpServers": [],
    });

    session
        .client
        .send_notification("$/cancel_request", json!({"requestId": pending.id()}))
        .await?;
    let reply = pending.wait_within(Duration::from_secs(2)).await?;
    assert_eq!(error_code(&reply), Some(-32800), "{reply}");

    // The program of the cancelled start still runs, so its id stays held and no second program starts on it.
    let refused = session
        .client
        .call("session/resume", resume.clone())
        .await?;
    assert_eq!(error_code(&refused), Some(-32600), "{refused}");
    assert_eq!(
        driver.count(),
        opened + 1,
        "a refused start never reaches the driver"
    );

    record.end_program();
    // The server frees the id on its own task once the program has ended, so an attempt made right after may still be refused.
    let mut fresh = session
        .client
        .call("session/resume", resume.clone())
        .await?;
    for _ in 0..100 {
        if fresh.get("error").is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        fresh = session
            .client
            .call("session/resume", resume.clone())
            .await?;
    }
    assert!(
        fresh.get("error").is_none(),
        "the id is free once its program has ended: {fresh}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}
