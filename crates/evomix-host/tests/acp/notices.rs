//! Notices of EvoMix's own reach only a client that asked for them in `initialize`, in the order of the calls.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionUpdate;
use evomix_host::acp::DriverError;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_frames::{error_code, has_method, written_frames};
use crate::wire_harness::WireClient;
use crate::wire_session::WireSession;

fn asking_for_both() -> Value {
    json!({"_meta": {"evomix/problem": true, "evomix/messageTaken": true}})
}

pub(crate) fn message_chunk(text: &str) -> Result<SessionUpdate, DriverError> {
    serde_json::from_value(json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": text}
    }))
    .map_err(|error| DriverError::general(error.to_string()))
}

/// Opens a session for a client that sends `capabilities` in `initialize`.
async fn open_with(capabilities: Value) -> TestResult<(Arc<MockDriver>, WireSession)> {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client.initialize_with(json!(1), capabilities).await?;
    let session = WireSession::open_first(client, &driver).await?;
    Ok((driver, session))
}

/// Flushes the queued updates and notices, then returns every frame written so far.
///
/// The refused request is answered after everything queued before it, so its answer marks the end.
async fn settle(session: &WireSession) -> TestResult<Vec<Value>> {
    session.record.updates.flush().await?;
    let refused = session.client.call("probe/method", json!({})).await?;
    assert_eq!(error_code(&refused), Some(-32601), "{refused}");
    written_frames(&session.client)
}

/// The method of every session update and notice of EvoMix, in wire order.
fn notification_methods(frames: &[Value]) -> Vec<&str> {
    frames
        .iter()
        .filter_map(|frame| frame.get("method").and_then(Value::as_str))
        .filter(|method| *method == "session/update" || method.starts_with("_evomix/"))
        .collect()
}

fn frame_with_method<'frames>(
    frames: &'frames [Value],
    method: &str,
) -> TestResult<&'frames Value> {
    frames
        .iter()
        .find(|frame| has_method(frame, method))
        .ok_or_else(|| format!("no {method} on the wire").into())
}

/// Repeats `attempt` until the connection refuses it, which happens once its writer has gone.
async fn until_refused<F, Fut>(mut attempt: F) -> TestResult<DriverError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(), DriverError>>,
{
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Err(error) = attempt().await {
                return error;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| "the connection still took a notice after it closed".into())
}

#[tokio::test]
async fn initialize_advertises_every_notice_in_agent_capabilities_meta() -> TestResult {
    let client = WireClient::start(MockDriver::new());
    let reply = client.initialize().await?;
    assert_eq!(
        reply["result"]["agentCapabilities"]["_meta"],
        json!({"evomix/problem": true, "evomix/messageTaken": true, "evomix/ownWork": true}),
        "{reply}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_notice_reaches_only_a_client_that_asked_with_the_boolean_true() -> TestResult {
    // The value 1 does not ask for message_taken, although problem is asked for.
    let (_driver, session) =
        open_with(json!({"_meta": {"evomix/problem": true, "evomix/messageTaken": 1}})).await?;
    session
        .record
        .updates
        .problem("agent_ended", "the agent is gone")
        .await?;
    session.record.updates.message_taken().await?;
    let frames = settle(&session).await?;
    assert_eq!(
        notification_methods(&frames),
        ["_evomix/problem"],
        "message_taken was not asked for: {frames:?}"
    );
    Ok(())
}

#[tokio::test]
async fn notices_and_updates_reach_the_wire_in_the_order_of_the_calls() -> TestResult {
    let (_driver, session) = open_with(asking_for_both()).await?;
    let updates = &session.record.updates;
    updates.send(message_chunk("first")?).await?;
    updates.problem("hook_fault", "lost one event").await?;
    updates.message_taken().await?;
    updates.send(message_chunk("second")?).await?;
    let frames = settle(&session).await?;
    assert_eq!(
        notification_methods(&frames),
        [
            "session/update",
            "_evomix/problem",
            "_evomix/message_taken",
            "session/update"
        ],
        "{frames:?}"
    );
    assert_eq!(
        frame_with_method(&frames, "_evomix/problem")?["params"],
        json!({"sessionId": session.id, "kind": "hook_fault", "detail": "lost one event"})
    );
    assert_eq!(
        frame_with_method(&frames, "_evomix/message_taken")?["params"],
        json!({"sessionId": session.id})
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_mcp_server_is_named_and_a_problem_cannot_stand_for_it() -> TestResult {
    let (_driver, session) = open_with(asking_for_both()).await?;
    session
        .record
        .updates
        .mcp_server_failed("docs", "CONNECT_TIMEOUT after 30 seconds")
        .await?;
    let frames = settle(&session).await?;
    assert_eq!(
        frame_with_method(&frames, "_evomix/problem")?["params"],
        json!({
            "sessionId": session.id,
            "kind": "mcp_server_failed",
            "server": "docs",
            "detail": "CONNECT_TIMEOUT after 30 seconds"
        })
    );
    let refused = session
        .record
        .updates
        .problem("mcp_server_failed", "no server named")
        .await;
    assert!(
        refused.is_err(),
        "a problem of kind mcp_server_failed must name its server"
    );
    Ok(())
}

#[tokio::test]
async fn a_notice_after_the_connection_closed_fails_like_an_update() -> TestResult {
    let (_driver, session) = open_with(asking_for_both()).await?;
    let updates = session.record.updates.clone();
    session.client.shutdown_and_join().await??;
    let refused_update = until_refused(|| {
        let updates = updates.clone();
        async move { updates.send(message_chunk("late")?).await }
    })
    .await?;
    let refused_problem = updates
        .problem("hook_fault", "late")
        .await
        .err()
        .ok_or("a problem was accepted after the connection closed")?;
    let refused_taken = updates
        .message_taken()
        .await
        .err()
        .ok_or("message_taken was accepted after the connection closed")?;
    assert_eq!(refused_problem.to_string(), refused_update.to_string());
    assert_eq!(refused_taken.to_string(), refused_update.to_string());
    Ok(())
}
