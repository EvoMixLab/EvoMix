//! `session/load` and `session/resume`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionUpdate;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::startup_settings::{assert_removed, last_attempted};
use crate::wire_frames::{
    error_code, error_session_id, has_method, response_index, session_update_indices,
    written_frames,
};
use crate::wire_harness::{PendingResponse, WireClient};
use crate::wire_session::text_prompt;

const LOADED: &str = "load-sess-1";
const RESUMED: &str = "res-sess-9";

fn earlier_history() -> TestResult<Vec<SessionUpdate>> {
    let updates = json!([
        {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "earlier user"}},
        {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "earlier assistant"}},
        {"sessionUpdate": "tool_call", "toolCallId": "toolu_hist", "title": "Bash", "kind": "execute", "status": "pending", "rawInput": {"command": "ls"}},
        {"sessionUpdate": "tool_call_update", "toolCallId": "toolu_hist", "status": "completed"},
    ]);
    Ok(serde_json::from_value(updates)?)
}

fn existing_session(session_id: &str) -> Value {
    json!({"sessionId": session_id, "cwd": "/tmp", "mcpServers": []})
}

/// Opens an existing session with `method`, and returns the id of that request.
async fn open_existing(client: &WireClient, method: &str, session_id: &str) -> TestResult<Value> {
    let call = client
        .start_call(method, existing_session(session_id))
        .await?;
    let request_id = call.id();
    let reply = call.wait().await?;
    assert_eq!(reply.get("id"), Some(&request_id));
    assert_eq!(reply["result"], json!({}));
    Ok(request_id)
}

async fn assert_prompt_ends_turn(client: &WireClient, session_id: &str, text: &str) -> TestResult {
    let reply = client
        .call("session/prompt", text_prompt(session_id, text))
        .await?;
    assert_eq!(reply["result"]["stopReason"], json!("end_turn"));
    Ok(())
}

fn assert_history_precedes_response(frames: &[Value], load_id: &Value) -> TestResult {
    let response = response_index(frames, load_id)
        .ok_or("session/load response line not found in raw bytes")?;
    let replayed = session_update_indices(frames);
    assert_eq!(
        replayed.len(),
        4,
        "expected exactly 4 replayed session/update frames: {frames:?}"
    );
    assert!(
        replayed.iter().all(|index| *index < response),
        "all history updates precede response on wire"
    );
    let kinds: Vec<&str> = replayed
        .iter()
        .filter_map(|index| frames[*index].pointer("/params/update/sessionUpdate"))
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        kinds,
        vec![
            "user_message_chunk",
            "agent_message_chunk",
            "tool_call",
            "tool_call_update"
        ]
    );
    Ok(())
}

fn assert_nothing_replayed(frames: &[Value], load_id: &Value, resume_id: &Value) -> TestResult {
    let loaded = response_index(frames, load_id).ok_or("session/load response line missing")?;
    let resumed =
        response_index(frames, resume_id).ok_or("session/resume response line missing")?;
    let replayed = frames[(loaded + 1)..resumed].iter().any(|frame| {
        has_method(frame, "session/update")
            && frame.pointer("/params/sessionId").and_then(Value::as_str) == Some(RESUMED)
    });
    assert!(!replayed, "session/resume MUST NOT replay history");
    Ok(())
}

async fn assert_missing_session_is_cleaned_up(
    client: &WireClient,
    driver: &MockDriver,
) -> TestResult {
    driver.load_not_found.store(true, Ordering::SeqCst);
    let not_found = client
        .call("session/load", existing_session("missing-sess"))
        .await?;
    assert_eq!(error_code(&not_found), Some(-32002));
    assert_eq!(error_session_id(&not_found), Some("missing-sess"));
    assert_removed(&last_attempted(driver)?, "session/load");
    Ok(())
}

#[tokio::test]
async fn session_load_replays_history_before_response_and_resume_replays_nothing() -> TestResult {
    let driver = MockDriver::new();
    *lock(&driver.load_history) = earlier_history()?;
    let client = WireClient::start(driver.clone());
    client.initialize().await?;

    let load_id = open_existing(&client, "session/load", LOADED).await?;
    assert!(lock(&driver.load_ids).contains(&LOADED.to_owned()));
    assert_history_precedes_response(&written_frames(&client)?, &load_id)?;
    assert_prompt_ends_turn(&client, LOADED, "go").await?;

    let resume_id = open_existing(&client, "session/resume", RESUMED).await?;
    assert!(lock(&driver.resume_ids).contains(&RESUMED.to_owned()));
    assert_nothing_replayed(&written_frames(&client)?, &load_id, &resume_id)?;
    assert_prompt_ends_turn(&client, RESUMED, "continue").await?;

    assert_missing_session_is_cleaned_up(&client, &driver).await?;

    let without_session_id = client
        .call("session/load", json!({"cwd": "/tmp", "mcpServers": []}))
        .await?;
    assert_eq!(error_code(&without_session_id), Some(-32602));

    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn load_and_resume_refuse_session_ids_that_could_name_a_path_or_an_option() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client.initialize().await?;

    for (method, session_id) in [
        ("session/load", "../escape"),
        ("session/resume", "--settings"),
        ("session/load", "a/b"),
        ("session/resume", ""),
    ] {
        let reply = client.call(method, existing_session(session_id)).await?;
        assert_eq!(
            error_code(&reply),
            Some(-32602),
            "{method} {session_id:?}: {reply}"
        );
    }
    assert!(
        lock(&driver.load_ids).is_empty() && lock(&driver.resume_ids).is_empty(),
        "refused ids never reach the driver"
    );

    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn load_and_resume_missing_session_error_carry_message_and_data_session_id() -> TestResult {
    let driver = MockDriver::new();
    driver.load_not_found.store(true, Ordering::SeqCst);
    driver.resume_not_found.store(true, Ordering::SeqCst);
    let client = WireClient::start(driver.clone());
    client.initialize().await?;

    for (method, session_id) in [
        ("session/load", "missing-load-1"),
        ("session/resume", "missing-resume-2"),
    ] {
        let reply = client.call(method, existing_session(session_id)).await?;
        assert_eq!(error_code(&reply), Some(-32002));
        assert_eq!(error_session_id(&reply), Some(session_id));
        assert!(
            reply
                .pointer("/error/message")
                .and_then(Value::as_str)
                .is_some_and(|message| message.contains("No conversation found with session ID")),
            "{method} error.message keeps driver reason: {reply}"
        );
    }

    for path in lock(&driver.attempted_settings).iter() {
        assert_removed(path, "load/resume");
    }
    client.shutdown_and_join().await??;
    Ok(())
}

type WaitingPrompt = (
    WireClient,
    Arc<MockDriver>,
    PendingResponse,
    PendingResponse,
);

/// Starts a load whose history is still going out, with a prompt that waits for the load's answer.
async fn start_load_with_waiting_prompt() -> TestResult<WaitingPrompt> {
    let driver = MockDriver::new();
    // More history than a reading client takes quickly, so the load's answer is still out while a prompt arrives.
    let history: Vec<SessionUpdate> = (0..500)
        .map(|_| {
            json!({
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "x".repeat(48 * 1024)}
            })
        })
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()?;
    *lock(&driver.load_history) = history;
    let client = WireClient::start(driver.clone());
    client.initialize().await?;

    let load = client
        .start_call("session/load", existing_session(LOADED))
        .await?;
    eventually(|| driver.count() == 1).await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let prompt = client
        .start_call("session/prompt", text_prompt(LOADED, "go"))
        .await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        driver.record(0)?.prompt_count(),
        0,
        "the prompt waits for the answer to the load"
    );
    Ok((client, driver, load, prompt))
}

#[tokio::test]
async fn a_prompt_during_load_history_waits_for_the_load_answer() -> TestResult {
    let (client, driver, load, prompt) = start_load_with_waiting_prompt().await?;
    let load_id = load.id();
    let prompt_id = prompt.id();

    let load_reply = load.wait_within(Duration::from_secs(10)).await?;
    assert!(load_reply.get("result").is_some(), "{load_reply}");
    let prompt_reply = prompt.wait_within(Duration::from_secs(10)).await?;
    assert_eq!(
        prompt_reply["result"]["stopReason"],
        json!("end_turn"),
        "{prompt_reply}"
    );
    assert_eq!(driver.record(0)?.prompt_count(), 1);

    let frames = written_frames(&client)?;
    let load_at = response_index(&frames, &load_id).ok_or("load response missing")?;
    let prompt_at = response_index(&frames, &prompt_id).ok_or("prompt response missing")?;
    let history_at = frames
        .iter()
        .position(|frame| {
            has_method(frame, "session/update")
                && frame.pointer("/params/update/sessionUpdate")
                    == Some(&json!("agent_message_chunk"))
        })
        .ok_or("history updates missing")?;
    assert!(
        history_at < load_at && load_at < prompt_at,
        "history, then the load answer, then the prompt: {history_at} {load_at} {prompt_at}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancel_during_load_history_answers_the_prompt_cancelled() -> TestResult {
    let (client, driver, load, prompt) = start_load_with_waiting_prompt().await?;
    let prompt_id = prompt.id();
    client
        .send_notification("session/cancel", json!({"sessionId": LOADED}))
        .await?;

    let prompt_reply = prompt.wait_within(Duration::from_secs(10)).await?;
    assert_eq!(
        prompt_reply["result"]["stopReason"],
        json!("cancelled"),
        "a prompt waiting for the load is answered cancelled: {prompt_reply}"
    );
    assert_eq!(
        driver.record(0)?.prompt_count(),
        0,
        "the cancelled prompt never reaches the driver"
    );
    let load_reply = load.wait_within(Duration::from_secs(10)).await?;
    assert!(load_reply.get("result").is_some(), "{load_reply}");

    let frames = written_frames(&client)?;
    let prompt_at = response_index(&frames, &prompt_id).ok_or("prompt response missing")?;
    assert_eq!(
        frames[prompt_at]["result"]["stopReason"],
        json!("cancelled"),
        "{:?}",
        frames[prompt_at]
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancel_request_during_load_history_answers_the_prompt_cancelled() -> TestResult {
    let (client, driver, load, prompt) = start_load_with_waiting_prompt().await?;
    client
        .send_notification("$/cancel_request", json!({"requestId": prompt.id()}))
        .await?;

    let prompt_reply = prompt.wait_within(Duration::from_secs(10)).await?;
    assert_eq!(
        prompt_reply["result"]["stopReason"],
        json!("cancelled"),
        "$/cancel_request on a prompt waiting for the load is answered cancelled: {prompt_reply}"
    );
    assert!(
        prompt_reply.get("error").is_none(),
        "must NOT be -32800 error: {prompt_reply}"
    );
    assert_eq!(
        driver.record(0)?.prompt_count(),
        0,
        "the cancelled prompt never reaches the driver"
    );
    let load_reply = load.wait_within(Duration::from_secs(10)).await?;
    assert!(load_reply.get("result").is_some(), "{load_reply}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_second_prompt_during_load_history_is_refused_not_queued() -> TestResult {
    let (client, driver, load, prompt) = start_load_with_waiting_prompt().await?;
    let load_id = load.id();
    let prompt_id = prompt.id();
    let second = client
        .start_call("session/prompt", text_prompt(LOADED, "again"))
        .await?;
    let second_id = second.id();
    let second_reply = second.wait_within(Duration::from_secs(10)).await?;
    assert_eq!(
        second_reply["error"]["code"],
        json!(-31002),
        "a second prompt while one waits for the load is refused: {second_reply}"
    );
    assert_eq!(
        driver.record(0)?.prompt_count(),
        0,
        "the refused prompt never reaches the driver"
    );

    client
        .send_notification("session/cancel", json!({"sessionId": LOADED}))
        .await?;
    let prompt_reply = prompt.wait_within(Duration::from_secs(10)).await?;
    assert_eq!(
        prompt_reply["result"]["stopReason"],
        json!("cancelled"),
        "{prompt_reply}"
    );
    let load_reply = load.wait_within(Duration::from_secs(10)).await?;
    assert!(load_reply.get("result").is_some(), "{load_reply}");

    let frames = written_frames(&client)?;
    // The refusal is an error frame, which `response_index` does not match.
    let refused_at = frames
        .iter()
        .position(|frame| frame.get("id") == Some(&second_id))
        .ok_or("refusal missing")?;
    let load_at = response_index(&frames, &load_id).ok_or("load response missing")?;
    assert!(
        refused_at < load_at,
        "the refusal comes while the load still sends its history: {refused_at} {load_at}"
    );
    assert!(
        response_index(&frames, &prompt_id).is_some(),
        "the first prompt is answered"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
