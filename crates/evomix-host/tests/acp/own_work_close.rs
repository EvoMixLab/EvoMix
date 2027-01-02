//! A close stops the work that Claude Code started itself, and is answered only once that work has ended.

use std::time::Duration;

use agent_client_protocol::v1::schema::StopReason;
use evomix_host::acp::outgoing::OwnWorkEnd;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::wire_harness::WireClient;
use crate::wire_session::WireSession;

/// Opens a session for a client that asks for the work that Claude Code starts itself.
async fn open_asking_for_own_work() -> TestResult<WireSession> {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    let capabilities: Value = json!({"_meta": {"evomix/ownWork": true}});
    client.initialize_with(json!(1), capabilities).await?;
    WireSession::open_first(client, &driver).await
}

#[tokio::test]
async fn a_close_stops_own_work_and_is_answered_once_that_work_has_ended() -> TestResult {
    let session = open_asking_for_own_work().await?;
    session.record.updates.own_work_started().await?;
    let mut close = session
        .client
        .start_call("session/close", json!({"sessionId": session.id}))
        .await?;

    eventually(|| session.record.cancel_count() == 1).await?;
    assert!(
        close
            .reply_within(Duration::from_millis(300))
            .await
            .is_none(),
        "the close was answered while the work of Claude Code still ran"
    );

    session
        .record
        .updates
        .own_work_ended(OwnWorkEnd::Stopped {
            stop_reason: StopReason::Cancelled,
        })
        .await?;
    let answer = close.wait().await?;
    assert!(answer.get("result").is_some(), "{answer}");
    session.client.shutdown_and_join().await??;
    Ok(())
}
