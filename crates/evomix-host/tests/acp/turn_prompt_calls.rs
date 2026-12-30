//! A driver answer that names its turn closes the open calls of that turn, and only those, before it is answered.

use evomix_host::acp::{DriverError, TurnOutcome};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::wire_frames::{error_code, written_frames};
use crate::wire_session::WireSession;

/// The `(frame index, status)` of every update about one call, in the order they were written.
fn statuses(frames: &[Value], tool_id: &str) -> Vec<(usize, String)> {
    frames
        .iter()
        .enumerate()
        .filter(|(_, frame)| frame["method"] == json!("session/update"))
        .filter(|(_, frame)| frame["params"]["update"]["toolCallId"] == json!(tool_id))
        .filter_map(|(index, frame)| {
            let status = frame["params"]["update"]["status"].as_str()?;
            Some((index, status.to_owned()))
        })
        .collect()
}

/// The index of the response that answers request `id`.
fn reply_index(frames: &[Value], id: &Value) -> TestResult<usize> {
    frames
        .iter()
        .position(|frame| frame.get("method").is_none() && frame.get("id") == Some(id))
        .ok_or_else(|| format!("no response for {id}").into())
}

/// Whether the last status written for a call is `failed`, and it was written before the response.
fn failed_before(frames: &[Value], tool_id: &str, response: usize) -> bool {
    statuses(frames, tool_id)
        .last()
        .is_some_and(|(index, status)| status == "failed" && *index < response)
}

#[tokio::test]
async fn a_named_answer_closes_only_the_calls_of_its_turn() -> TestResult {
    let driver = MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let tools = &ctx.record.tools;
            let input = json!({"command": "ls"});
            tools
                .bind_tool_use("toolu_a", "Bash", &input, Some("prompt-a"))
                .await;
            tools
                .bind_tool_use("toolu_b", "Bash", &input, Some("prompt-b"))
                .await;
            Ok(TurnOutcome::end_turn().with_prompt_id("prompt-b"))
        })
    });
    let session = WireSession::start(driver).await?;
    let reply = session.prompt("run").await?;
    assert_eq!(
        reply["result"],
        json!({"stopReason": "end_turn"}),
        "{reply}"
    );

    let frames = written_frames(&session.client)?;
    let response = reply_index(&frames, &reply["id"])?;
    assert!(failed_before(&frames, "toolu_b", response), "{frames:?}");
    let other = statuses(&frames, "toolu_a");
    assert!(
        other.iter().all(|(_, status)| status != "failed"),
        "a call of another prompt stays open: {other:?}"
    );

    session
        .record
        .tools
        .complete_tool("toolu_a", false, "done", None)
        .await;
    eventually(|| {
        written_frames(&session.client).is_ok_and(|frames| {
            statuses(&frames, "toolu_a")
                .last()
                .map(|(_, status)| status.as_str())
                == Some("completed")
        })
    })
    .await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_named_answer_to_a_cancelled_turn_closes_its_calls_as_cancelled() -> TestResult {
    let driver = MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let input = json!({"command": "sleep 9"});
            ctx.record
                .tools
                .bind_tool_use("toolu_c", "Bash", &input, Some("prompt-c"))
                .await;
            let mut cancel_rx = ctx.cancel_rx.clone();
            let _ = cancel_rx.changed().await;
            Ok(TurnOutcome::end_turn().with_prompt_id("prompt-c"))
        })
    });
    let session = WireSession::start(driver).await?;
    let pending = session.start_prompt("run", 1).await?;
    session.cancel().await?;
    let reply = pending.wait().await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");

    let frames = written_frames(&session.client)?;
    let response = reply_index(&frames, &reply["id"])?;
    assert!(failed_before(&frames, "toolu_c", response), "{frames:?}");
    let text = frames
        .iter()
        .filter(|frame| frame["params"]["update"]["toolCallId"] == json!("toolu_c"))
        .filter_map(|frame| frame["params"]["update"]["content"][0]["content"]["text"].as_str())
        .next_back();
    assert_eq!(text, Some("Cancelled"), "{frames:?}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_named_error_closes_its_calls_before_the_error_reply() -> TestResult {
    let driver = MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let input = json!({"command": "ls d"});
            ctx.record
                .tools
                .bind_tool_use("toolu_d", "Bash", &input, Some("prompt-d"))
                .await;
            Err(DriverError::general("the model stopped").with_prompt_id("prompt-d"))
        })
    });
    let session = WireSession::start(driver).await?;
    let reply = session.prompt("run").await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert!(
        !reply.to_string().contains("prompt-d"),
        "the prompt id stays off the wire: {reply}"
    );

    let frames = written_frames(&session.client)?;
    let response = reply_index(&frames, &reply["id"])?;
    assert!(failed_before(&frames, "toolu_d", response), "{frames:?}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_call_known_without_a_prompt_id_is_closed_by_the_answer_for_its_turn() -> TestResult {
    let driver = MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let tools = &ctx.record.tools;
            let input = json!({"command": "ls e"});
            tools.record_pre_tool("s", "toolu_e", "Bash", &input).await;
            tools
                .bind_tool_use("toolu_e", "Bash", &input, Some("prompt-e"))
                .await;
            tools
                .bind_tool_use("toolu_f", "Bash", &input, Some("prompt-f"))
                .await;
            Ok(TurnOutcome::end_turn().with_prompt_id("prompt-e"))
        })
    });
    let session = WireSession::start(driver).await?;
    let reply = session.prompt("run").await?;
    assert_eq!(reply["result"]["stopReason"], json!("end_turn"), "{reply}");

    let frames = written_frames(&session.client)?;
    let response = reply_index(&frames, &reply["id"])?;
    assert!(failed_before(&frames, "toolu_e", response), "{frames:?}");
    let other = statuses(&frames, "toolu_f");
    assert!(
        other.iter().all(|(_, status)| status != "failed"),
        "the call of prompt-f stays open: {other:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}
