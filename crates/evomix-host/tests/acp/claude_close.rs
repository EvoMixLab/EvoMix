//! Closing a Claude Code session: the process goes, and what happens when it cannot.

use std::time::Duration;

use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{
    FakeClaude, call, config, error_kind, error_message, gone_within, new_session,
};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn closing_a_session_ends_claude_and_closing_again_is_accepted() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;
    let result = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let session_id = result["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?;
    let pid = fake.pid()?;

    let closed = call(&client, "session/close", json!({"sessionId": session_id})).await?;
    assert!(closed.get("result").is_some(), "closing succeeds: {closed}");
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "claude is gone after the session is closed"
    );
    let again = call(&client, "session/close", json!({"sessionId": session_id})).await?;
    assert!(
        again.get("result").is_some(),
        "closing again succeeds: {again}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn closing_a_session_whose_watcher_is_gone_reports_that_claude_may_still_run() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_with(&[("FAKE_CLAUDE_MODE", "kill-watcher")]);
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let result = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let session_id = result["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?;
    fake.wait_ready().await?;
    fake.wait_recorded("killed-watcher").await?;

    let closed = call(&client, "session/close", json!({"sessionId": session_id})).await?;
    assert_eq!(error_code(&closed), Some(-31000), "{closed}");
    assert_eq!(error_kind(&closed), Some("close_failed"), "{closed}");
    assert!(
        error_message(&closed).contains("may still be running"),
        "the error gives the reason: {closed}"
    );
    let again = call(&client, "session/close", json!({"sessionId": session_id})).await?;
    assert!(
        again.get("result").is_some(),
        "closing again succeeds: {again}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
