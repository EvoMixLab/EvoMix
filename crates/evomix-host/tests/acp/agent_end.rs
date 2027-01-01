//! Claude Code has ended by itself: the driver says so, the server closes the session, and its prompts are refused.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};

use evomix_host::acp::{AcpServerConfig, DriverError, DriverErrorKind, TurnOutcome};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::TestResult;
use crate::cancel::driver_ignoring_cancel;
use crate::http_client::post_url;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::wire_frames::{error_code, has_method, response_index, written_frames};
use crate::wire_harness::{WireClient, fast_config};
use crate::wire_session::{WireSession, asking_session, open_session, text_prompt};

const AGENT_ENDED: i64 = -32002;

/// A driver whose first prompt waits until `release` is set and then ends its turn.
fn driver_holding_first_prompt(release: watch::Receiver<bool>) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |_ctx, index, _blocks| {
        let mut release = release.clone();
        Box::pin(async move {
            if index == 0 {
                let _ = release.wait_for(|done| *done).await;
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

fn resume_params(session_id: &str) -> Value {
    json!({"sessionId": session_id, "cwd": "/tmp", "mcpServers": []})
}

fn assert_agent_ended(frame: &Value, session_id: &str, detail: &str) {
    assert_eq!(error_code(frame), Some(AGENT_ENDED), "{frame}");
    let message = frame["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("Claude Code has ended"), "{frame}");
    assert!(
        message.contains("session/load") && message.contains("session/resume"),
        "the message names the two ways on: {frame}"
    );
    assert_eq!(
        frame["error"]["data"]["kind"],
        json!("agent_ended"),
        "{frame}"
    );
    assert_eq!(
        frame["error"]["data"]["sessionId"],
        json!(session_id),
        "{frame}"
    );
    assert_eq!(frame["error"]["data"]["detail"], json!(detail), "{frame}");
}

#[tokio::test]
async fn an_end_while_idle_closes_the_driver_and_refuses_the_next_prompt() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    session.record.agent_end.ended("the agent quit");
    eventually(|| session.record.close_count() == 1).await?;

    let refused = session.prompt("after the end").await?;
    assert_agent_ended(&refused, &session.id, "the agent quit");
    assert_eq!(
        session.record.prompt_count(),
        0,
        "no prompt reaches the driver after the end"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_end_during_a_prompt_keeps_the_answer_of_that_prompt() -> TestResult {
    let (release, gate) = watch::channel(false);
    let session = WireSession::start(driver_holding_first_prompt(gate)).await?;
    let pending = session.start_prompt("work", 1).await?;

    session.record.agent_end.ended("the agent quit mid-turn");
    assert_eq!(
        session.record.close_count(),
        0,
        "the driver is not closed while its prompt runs"
    );
    release.send_replace(true);
    let answer = pending.wait().await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("end_turn"),
        "{answer}"
    );

    eventually(|| session.record.close_count() == 1).await?;
    let refused = session.prompt("after the turn").await?;
    assert_agent_ended(&refused, &session.id, "the agent quit mid-turn");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_load_waits_for_the_close_that_the_end_started_and_then_continues() -> TestResult {
    let driver = MockDriver::new();
    let session = WireSession::start(driver.clone()).await?;
    let release = session.record.hold_close();
    session.record.agent_end.ended("the agent quit");
    eventually(|| session.record.close_count() == 1).await?;

    let load = json!({"sessionId": session.id, "cwd": "/tmp", "mcpServers": []});
    let mut loading = session.client.start_call("session/load", load).await?;
    assert!(
        loading
            .reply_within(Duration::from_millis(300))
            .await
            .is_none(),
        "a load must wait while the driver's close runs"
    );
    release.send_replace(true);
    let loaded = loading.wait().await?;
    assert!(loaded.get("error").is_none(), "{loaded}");
    assert_eq!(
        driver.count(),
        2,
        "the loaded session has a driver of its own"
    );

    let answer = session
        .client
        .call("session/prompt", text_prompt(&session.id, "again"))
        .await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("end_turn"),
        "{answer}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_resume_after_the_end_continues_the_conversation() -> TestResult {
    let driver = MockDriver::new();
    let session = WireSession::start(driver.clone()).await?;
    session.record.agent_end.ended("the agent quit");
    eventually(|| session.record.close_count() == 1).await?;

    let resumed = session
        .client
        .call("session/resume", resume_params(&session.id))
        .await?;
    assert!(resumed.get("error").is_none(), "{resumed}");
    let answer = session
        .client
        .call("session/prompt", text_prompt(&session.id, "again"))
        .await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("end_turn"),
        "{answer}"
    );
    assert_eq!(
        driver.count(),
        2,
        "the resumed session has a driver of its own"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_failed_end_close_refuses_a_resume_until_a_close_reports_it() -> TestResult {
    let driver = MockDriver::new();
    driver.fail_closes(DriverError::general("the driver did not stop"));
    let session = WireSession::start(driver.clone()).await?;
    session.record.agent_end.ended("the agent quit");
    eventually(|| session.record.close_count() == 1).await?;

    let refused = session
        .client
        .call("session/resume", resume_params(&session.id))
        .await?;
    assert_eq!(error_code(&refused), Some(-32600), "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("has not finished closing")),
        "the refusal says the session has not finished closing: {refused}"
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
        .call("session/resume", resume_params(&session.id))
        .await?;
    assert_eq!(error_code(&still_held), Some(-32600), "{still_held}");
    let again = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert!(again.get("error").is_none(), "{again}");
    let reopened = session
        .client
        .call("session/resume", resume_params(&session.id))
        .await?;
    assert!(reopened.get("error").is_none(), "{reopened}");
    assert_eq!(
        driver.count(),
        2,
        "the id opens again once a close has reported the failure"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_second_end_changes_nothing() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    session.record.agent_end.ended("the first end");
    session.record.agent_end.ended("a second end");
    eventually(|| session.record.close_count() == 1).await?;

    let refused = session.prompt("after the end").await?;
    assert_agent_ended(&refused, &session.id, "the first end");
    assert_eq!(session.record.close_count(), 1, "the driver is closed once");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_end_before_the_session_is_published_is_answered_as_the_driver_answers() -> TestResult {
    let driver = MockDriver::new();
    driver.end_on_start("the agent quit during its start");
    let client = WireClient::start(driver.clone());
    client.initialize().await?;
    let session_id = open_session(&client).await?;
    let record = driver.record(0)?;
    eventually(|| record.close_count() == 1).await?;

    let refused = client
        .call("session/prompt", text_prompt(&session_id, "after"))
        .await?;
    assert_agent_ended(&refused, &session_id, "the agent quit during its start");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_call_after_the_client_closed_the_session_changes_nothing() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let closed = session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert!(closed.get("error").is_none(), "{closed}");

    session.record.agent_end.ended("too late");
    assert_eq!(
        session.record.close_count(),
        1,
        "the client's close is the only close of the driver"
    );
    let refused = session.prompt("after").await?;
    assert_eq!(error_code(&refused), Some(AGENT_ENDED), "{refused}");
    assert!(
        refused["error"]["data"].get("kind").is_none(),
        "the session is gone, it has not ended: {refused}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

fn short_cancel_fallback() -> AcpServerConfig {
    let mut config = fast_config();
    config.cancel_fallback = Duration::from_millis(200);
    config
}

#[tokio::test]
async fn a_driver_that_ignores_cancel_announces_its_end_before_the_answer() -> TestResult {
    let session = asking_session(driver_ignoring_cancel(), short_cancel_fallback()).await?;
    let pending = session.start_prompt("hang on 401", 1).await?;
    let answer_id = pending.id();
    session.cancel().await?;
    let answer = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );

    let frames = written_frames(&session.client)?;
    let notice = frames
        .iter()
        .position(|frame| has_method(frame, "_evomix/problem"))
        .ok_or("no agent_ended notice was written")?;
    let answered =
        response_index(&frames, &answer_id).ok_or("the prompt answer was not written")?;
    assert!(
        notice < answered,
        "the notice comes before the answer: {frames:?}"
    );
    assert_eq!(
        frames[notice]["params"]["kind"],
        json!("agent_ended"),
        "{frames:?}"
    );

    let detail = frames[notice]["params"]["detail"]
        .as_str()
        .unwrap_or_default();
    let refused = session.prompt("after").await?;
    assert_agent_ended(&refused, &session.id, detail);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_driver_that_ignores_cancel_refuses_later_prompts_for_a_client_that_did_not_ask()
-> TestResult {
    let session =
        WireSession::start_with(driver_ignoring_cancel(), short_cancel_fallback()).await?;
    let pending = session.start_prompt("hang on 401", 1).await?;
    session.cancel().await?;
    let answer = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );

    let refused = session.prompt("after").await?;
    assert_eq!(error_code(&refused), Some(AGENT_ENDED), "{refused}");
    assert_eq!(
        refused["error"]["data"]["kind"],
        json!("agent_ended"),
        "{refused}"
    );
    let frames = written_frames(&session.client)?;
    assert!(
        frames
            .iter()
            .all(|frame| !has_method(frame, "_evomix/problem")),
        "a client that did not ask gets no notice"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver whose prompt ends with Claude Code's own end detail as soon as it is cancelled.
fn driver_ending_with_own_detail() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        let mut cancel_rx = ctx.cancel_rx.clone();
        Box::pin(async move {
            let _ = cancel_rx.changed().await;
            Err(DriverError::new(
                DriverErrorKind::General,
                "the terminal closed",
                String::new(),
                Some("agent_ended".to_owned()),
            ))
        })
    })
}

#[tokio::test]
async fn an_unsettled_cancel_keeps_the_drivers_own_end_detail_in_the_notice() -> TestResult {
    let session = asking_session(driver_ending_with_own_detail(), short_cancel_fallback()).await?;
    *lock(&session.record.cancel_delay) = Duration::from_secs(5);
    let pending = session.start_prompt("go", 1).await?;
    session.cancel().await?;
    let answer = pending.wait_within(Duration::from_secs(5)).await?;
    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );

    let frames = written_frames(&session.client)?;
    let notice = frames
        .iter()
        .find(|frame| has_method(frame, "_evomix/problem"))
        .ok_or("no agent_ended notice was written")?;
    assert_eq!(notice["params"]["kind"], json!("agent_ended"), "{frames:?}");
    assert_eq!(
        notice["params"]["detail"],
        json!("the terminal closed"),
        "the notice names the driver's own end, not the ignored cancel: {frames:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_session_the_server_ended_stops_its_forwarder() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let url = session.record.hook_url("PreToolUse")?;
    let pre = json!({
        "session_id": "s-ended", "tool_name": "Bash", "tool_input": {"command": "sleep 1"},
        "tool_use_id": "toolu_open", "hook_event_name": "PreToolUse",
    });
    assert_eq!(post_url(&url, &pre).await?.status, 200);
    eventually(|| {
        session
            .client
            .session_updates(&session.id)
            .iter()
            .any(|update| {
                update["sessionUpdate"] == "tool_call" && update["toolCallId"] == "toolu_open"
            })
    })
    .await?;
    session.record.agent_end.ended("it has crashed");
    eventually(|| session.record.close_count() == 1).await?;
    eventually(|| {
        session
            .client
            .session_updates(&session.id)
            .iter()
            .any(|update| {
                update["sessionUpdate"] == "tool_call_update"
                    && update["toolCallId"] == "toolu_open"
                    && update["status"] == "failed"
            })
    })
    .await?;
    let update = SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(
        TextContent::new("late update"),
    )));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if session.record.updates.send(update.clone()).await.is_err() {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("the forwarder of the ended session kept running".into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    session.client.shutdown_and_join().await??;
    Ok(())
}
