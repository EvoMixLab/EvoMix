//! A driver that ignored cancel is closed. Its session id stays held until that close ends and any failure is reported.

use std::time::Duration;

use evomix_host::acp::{AcpServerConfig, DriverError};
use serde_json::json;

use crate::TestResult;
use crate::cancel::driver_ignoring_cancel;
use crate::http_client::post_url;
use crate::mock::eventually;
use crate::wire_frames::error_code;
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

/// Long enough that the held driver close cannot time out while a test checks it.
const HELD_CLOSE_DEADLINE: Duration = Duration::from_secs(10);

fn held_close_config() -> AcpServerConfig {
    AcpServerConfig {
        cancel_fallback: Duration::from_millis(200),
        close_deadline: HELD_CLOSE_DEADLINE,
        ..fast_config()
    }
}

#[tokio::test]
async fn a_close_during_a_wedged_driver_close_is_answered_after_that_close() -> TestResult {
    let session = WireSession::start_with(driver_ignoring_cancel(), held_close_config()).await?;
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

/// The turn has no answer yet, so the person can still stop it, whichever way the client says so.
#[tokio::test]
async fn a_faulted_turn_stopped_during_a_wedged_driver_close_is_cancelled() -> TestResult {
    for method in ["session/cancel", "session/close", "$/cancel_request"] {
        let session =
            WireSession::start_with(driver_ignoring_cancel(), held_close_config()).await?;
        let release = session.record.hold_close();
        let mut pending = session.start_prompt("hang on 401", 1).await?;
        let url = session.record.hook_url("PostToolUse")?;
        assert_eq!(post_url(&url, &json!("not an object")).await?.status, 400);
        eventually(|| session.record.close_count() == 1).await?;

        let by_session = json!({"sessionId": session.id});
        match method {
            "session/close" => drop(session.client.start_call(method, by_session).await?),
            "session/cancel" => session.client.send_notification(method, by_session).await?,
            _ => {
                let by_request = json!({"requestId": pending.id()});
                session.client.send_notification(method, by_request).await?;
            }
        }
        let early = pending.reply_within(Duration::from_millis(300)).await;
        assert!(
            early.is_none(),
            "{method}: the driver still runs: {early:?}"
        );
        release.send_replace(true);

        let reply = pending.wait_within(Duration::from_secs(5)).await?;
        assert_eq!(
            reply["result"]["stopReason"],
            json!("cancelled"),
            "{method}: {reply}"
        );
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn a_start_for_the_id_during_a_wedged_driver_close_is_refused_until_it_ends() -> TestResult {
    let driver = driver_ignoring_cancel();
    let session = WireSession::start_with(driver.clone(), held_close_config()).await?;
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
    assert!(
        refused["error"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("has not finished closing")),
        "the refusal says the session has not finished closing: {refused}"
    );
    assert_eq!(
        driver.count(),
        1,
        "no second driver starts while the first one is closing"
    );
    release.send_replace(true);

    let reply = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    let reopened = session.client.call("session/resume", resume).await?;
    assert!(reopened.get("error").is_none(), "{reopened}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_failed_wedged_close_keeps_its_id_until_a_close_reports_it() -> TestResult {
    let driver = driver_ignoring_cancel();
    let session = WireSession::start_with(driver.clone(), held_close_config()).await?;
    session
        .record
        .fail_close(DriverError::general("the driver did not stop"));
    let pending = session.start_prompt("hang on 401", 1).await?;
    session.cancel().await?;
    let reply = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    assert_eq!(session.record.close_count(), 1, "the driver was asked once");

    let resume = json!({"sessionId": session.id, "cwd": "/tmp", "mcpServers": []});
    let refused = session
        .client
        .call("session/resume", resume.clone())
        .await?;
    assert_eq!(error_code(&refused), Some(-32600), "{refused}");
    assert_eq!(
        driver.count(),
        1,
        "the driver that failed to close is not replaced before the failure is reported"
    );

    let reported = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert_eq!(error_code(&reported), Some(-31000), "{reported}");
    assert_eq!(
        reported["error"]["data"]["kind"],
        json!("close_failed"),
        "{reported}"
    );
    let still_held = session
        .client
        .call("session/resume", resume.clone())
        .await?;
    assert_eq!(error_code(&still_held), Some(-32600), "{still_held}");
    assert_eq!(
        driver.count(),
        1,
        "a failed close keeps the id held until a second close answers"
    );

    let again = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert!(again.get("error").is_none(), "{again}");
    assert_eq!(
        session.record.close_count(),
        1,
        "a later close does not ask the driver again"
    );

    let reopened = session.client.call("session/resume", resume).await?;
    assert!(reopened.get("error").is_none(), "{reopened}");
    assert_eq!(driver.count(), 2, "the id opens again once it is reported");
    session.client.shutdown_and_join().await??;
    Ok(())
}
