//! What the client receives before the response that ends a turn.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::{CurrentModeUpdate, SessionInfoUpdate, SessionUpdate};
use evomix_host::acp::{DriverError, TurnOutcome};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_frames::{has_method, session_update_indices, written_frames};
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

fn message_chunk(text: &str) -> Result<SessionUpdate, DriverError> {
    serde_json::from_value(json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": text}
    }))
    .map_err(|err| DriverError::general(err.to_string()))
}

fn updates_of_tool<'frames>(frames: &'frames [Value], tool_id: &str) -> Vec<&'frames Value> {
    frames
        .iter()
        .filter(|frame| has_method(frame, "session/update"))
        .map(|frame| &frame["params"]["update"])
        .filter(|update| update.get("toolCallId").and_then(Value::as_str) == Some(tool_id))
        .collect()
}

fn status_of(update: &Value) -> Option<&str> {
    update.get("status").and_then(Value::as_str)
}

/// A driver whose first turn waits for a cancel, and then still sends a chunk and opens a tool.
fn driver_streaming_after_cancel() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, index, _blocks| {
        Box::pin(async move {
            if index == 0 {
                let mut cancel_rx = ctx.cancel_rx.clone();
                let _ = cancel_rx.changed().await;
            }
            let chunk = message_chunk(&format!("tail-{index}"))?;
            ctx.record.updates.send(chunk).await?;
            if index == 0 {
                ctx.record
                    .tools
                    .record_pre_tool("s", "toolu_c1", "Bash", &json!({"command": "sleep 5"}))
                    .await;
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

#[tokio::test]
async fn cancel_flushes_updates_and_sweeps_tools_before_response_on_wire() -> TestResult {
    let session = WireSession::start(driver_streaming_after_cancel()).await?;
    let pending = session.start_prompt("streaming", 1).await?;
    session.cancel().await?;
    let reply = pending.wait().await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"));

    let frames = written_frames(&session.client)?;
    let response = frames
        .iter()
        .position(|frame| frame.pointer("/result/stopReason") == Some(&json!("cancelled")))
        .ok_or("cancelled prompt response missing on wire")?;
    let updates = session_update_indices(&frames);
    let last_update = *updates.last().ok_or("no session/update emitted")?;
    assert!(
        last_update < response,
        "last update line {last_update} must precede response {response}"
    );

    for index in updates {
        let update = &frames[index]["params"]["update"];
        if update["sessionUpdate"] == json!("tool_call_update") {
            assert_ne!(status_of(update), Some("cancelled"));
        }
        if update["toolCallId"] == json!("toolu_c1") {
            assert!(
                index < response,
                "tool update for open tool must precede prompt response"
            );
        }
    }
    let last_status = updates_of_tool(&frames[..=response], "toolu_c1")
        .into_iter()
        .filter_map(status_of)
        .next_back();
    assert_eq!(last_status, Some("failed"));
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver that opens a tool, sends a chunk and then ignores the cancel.
fn driver_stuck_with_an_open_tool() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            ctx.record
                .tools
                .record_pre_tool("s", "toolu_s1", "Bash", &json!({"command": "sleep 99"}))
                .await;
            ctx.record.updates.send(message_chunk("half")?).await?;
            std::future::pending().await
        })
    })
}

#[tokio::test]
async fn a_driver_that_ignores_cancel_has_its_open_tool_closed_before_the_response() -> TestResult {
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_millis(200);
    let session = WireSession::start_with(driver_stuck_with_an_open_tool(), config).await?;
    let pending = session.start_prompt("run a tool", 1).await?;
    session.cancel().await?;
    let reply = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    assert_eq!(session.record.close_count(), 1, "the driver is closed");

    let frames = written_frames(&session.client)?;
    assert_updates_precede_prompt_response(&frames)?;
    let statuses: Vec<_> = updates_of_tool(&frames, "toolu_s1")
        .into_iter()
        .filter_map(status_of)
        .collect();
    assert_eq!(statuses, ["pending", "failed"]);
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver that ends its turn with two open tools and two updates that no client was promised.
fn driver_leaving_tools_open() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let updates = &ctx.record.updates;
            let tools = &ctx.record.tools;
            updates.send(message_chunk("first")?).await?;
            tools
                .record_pre_tool("s", "toolu_open1", "Bash", &json!({"command": "sleep 9"}))
                .await;
            tools.mark_in_progress("toolu_open1").await;
            tools
                .record_pre_tool("s", "toolu_open2", "Read", &json!({"file_path": "/tmp/a"}))
                .await;
            updates
                .send(message_chunk("last-chunk-before-end")?)
                .await?;

            let mode = CurrentModeUpdate::new("default");
            let mode_result = updates.send(SessionUpdate::CurrentModeUpdate(mode)).await;
            expect_refused(mode_result, "current_mode_update")?;
            let info = SessionInfoUpdate::new().title("should not leak");
            let info_result = updates.send(SessionUpdate::SessionInfoUpdate(info)).await;
            expect_refused(info_result, "session_info_update")?;
            Ok(TurnOutcome::end_turn())
        })
    })
}

/// A kind the client is never sent must come back to the driver as an error that names it.
fn expect_refused(result: Result<(), DriverError>, kind: &str) -> Result<(), DriverError> {
    match result {
        Err(error) if error.message.contains(kind) => Ok(()),
        Err(error) => Err(DriverError::general(format!(
            "{kind} refused without naming it: {}",
            error.message
        ))),
        Ok(()) => Err(DriverError::general(format!(
            "{kind} must be refused, not queued"
        ))),
    }
}

fn assert_updates_precede_prompt_response(frames: &[Value]) -> TestResult {
    let response = frames
        .iter()
        .position(|frame| {
            frame.get("id").is_some() && frame.pointer("/result/stopReason").is_some()
        })
        .ok_or("prompt response line not found")?;
    let updates = session_update_indices(frames);
    assert!(!updates.is_empty());
    assert!(
        updates.iter().all(|index| *index < response),
        "every session/update byte frame precedes prompt response"
    );
    Ok(())
}

fn assert_advertised_and_complete(update: &Value) {
    let kind = update["sessionUpdate"].as_str().unwrap_or_default();
    assert_ne!(kind, "current_mode_update");
    assert_ne!(kind, "session_info_update");
    if kind == "tool_call" {
        assert!(
            update.get("status").is_some(),
            "tool_call wire status explicit: {update}"
        );
        assert!(
            update.get("kind").is_some(),
            "tool_call wire kind explicit: {update}"
        );
    }
    if kind == "tool_call_update" {
        let status = status_of(update).unwrap_or_default();
        assert!(
            matches!(status, "pending" | "in_progress" | "completed" | "failed"),
            "invalid wire ToolCallStatus {status}"
        );
    }
}

#[tokio::test]
async fn turn_end_sweeps_open_tools_flushes_updates_first_and_refuses_unadvertised_variants()
-> TestResult {
    let session = WireSession::start(driver_leaving_tools_open()).await?;
    let frame = session.prompt("run tools").await?;
    assert_eq!(frame["result"]["stopReason"], json!("end_turn"));

    let frames = written_frames(&session.client)?;
    assert_updates_precede_prompt_response(&frames)?;
    for index in session_update_indices(&frames) {
        assert_advertised_and_complete(&frames[index]["params"]["update"]);
    }
    for tool_id in ["toolu_open1", "toolu_open2"] {
        let last_status = updates_of_tool(&frames, tool_id)
            .last()
            .and_then(|update| status_of(update));
        assert_eq!(
            last_status,
            Some("failed"),
            "open tool {tool_id} swept to failed before response"
        );
    }
    session.client.shutdown_and_join().await??;
    Ok(())
}
