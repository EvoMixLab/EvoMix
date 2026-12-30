//! A close that arrives while its session starts waits for the refused start, then reports the driver's failed close.

use std::time::Duration;

use evomix_host::acp::DriverError;
use serde_json::json;

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::wire_frames::error_code;
use crate::wire_harness::{WireClient, fast_config};

#[tokio::test(start_paused = true)]
async fn a_close_during_a_start_whose_driver_close_fails_reports_that_failure() -> TestResult {
    let driver = MockDriver::new();
    let release = driver.hold_startups();
    driver.fail_closes(DriverError::general("the driver did not stop"));
    let client = WireClient::start_with(driver.clone(), fast_config());
    client.initialize().await?;

    let load = json!({"sessionId": "held-start", "cwd": "/tmp", "mcpServers": []});
    let pending_load = client.start_call("session/load", load.clone()).await?;
    eventually(|| driver.load_entries() == 1).await?;
    let closing = client
        .start_call("session/close", json!({"sessionId": "held-start"}))
        .await?;
    // Paused time moves only when nothing else can run, so the close has been read before the start is released.
    tokio::time::sleep(Duration::from_millis(1)).await;
    release.send_replace(true);

    let refused = pending_load.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(error_code(&refused), Some(-32800), "{refused}");
    let reported = closing.wait().await?;
    assert_eq!(error_code(&reported), Some(-31000), "{reported}");
    assert_eq!(
        reported["error"]["data"]["kind"],
        json!("close_failed"),
        "{reported}"
    );
    let record = driver.record(0)?;
    assert_eq!(record.close_count(), 1, "the refused driver is closed once");
    assert!(
        record.updates.flush().await.is_err(),
        "a refused start stops the forwarder that passes on its updates"
    );

    let again = client
        .call("session/close", json!({"sessionId": "held-start"}))
        .await?;
    assert!(again.get("error").is_none(), "{again}");
    assert_eq!(
        record.close_count(),
        1,
        "a later close does not ask the driver again"
    );

    let reopened = client.call("session/load", load).await?;
    assert!(reopened.get("error").is_none(), "{reopened}");
    assert_eq!(
        driver.count(),
        2,
        "the id opens again once a close has reported the failure"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
