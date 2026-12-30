//! A driver that ignored cancel is closed, and its session id stays held until that close ends.

use std::time::Duration;

use serde_json::json;

use crate::TestResult;
use crate::cancel::driver_ignoring_cancel;
use crate::mock::eventually;
use crate::wire_frames::error_code;
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

/// Long enough that the held driver close cannot time out while a test checks it.
const HELD_CLOSE_DEADLINE: Duration = Duration::from_secs(10);

#[tokio::test]
async fn a_close_during_a_wedged_driver_close_is_answered_after_that_close() -> TestResult {
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_millis(200);
    config.close_deadline = HELD_CLOSE_DEADLINE;
    let session = WireSession::start_with(driver_ignoring_cancel(), config).await?;
    let release = session.record.hold_close();
    let pending = session.start_prompt("hang on 401", 1).await?;
    session.cancel().await?;
    eventually(|| session.record.close_count() == 1).await?;

    let mut closing = session
        .client
        .start_call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert!(
        closing
            .reply_within(Duration::from_millis(300))
            .await
            .is_none(),
        "a close must not be answered while the driver's close is still running"
    );
    release.send_replace(true);

    let closed = closing.wait().await?;
    assert!(closed.get("error").is_none(), "{closed}");
    assert_eq!(session.record.close_count(), 1, "the driver is closed once");
    let reply = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_start_for_the_id_during_a_wedged_driver_close_is_refused_until_it_ends() -> TestResult {
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_millis(200);
    config.close_deadline = HELD_CLOSE_DEADLINE;
    let session = WireSession::start_with(driver_ignoring_cancel(), config).await?;
    let release = session.record.hold_close();
    let pending = session.start_prompt("hang on 401", 1).await?;
    session.cancel().await?;
    eventually(|| session.record.close_count() == 1).await?;

    let resume = json!({"sessionId": session.id, "cwd": "/tmp", "mcpServers": []});
    let refused = session
        .client
        .call("session/resume", resume.clone())
        .await?;
    assert_eq!(
        error_code(&refused),
        Some(-32600),
        "an id whose driver is still closing stays held: {refused}"
    );
    release.send_replace(true);

    let reply = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    let reopened = session.client.call("session/resume", resume).await?;
    assert!(reopened.get("error").is_none(), "{reopened}");
    session.client.shutdown_and_join().await??;
    Ok(())
}
