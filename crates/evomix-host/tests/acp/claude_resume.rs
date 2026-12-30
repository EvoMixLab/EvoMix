//! Resuming a Claude Code session: Claude Code continues the conversation it keeps.

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{call, error_message};
use crate::claude_session::{Session, open, resume_params};
use crate::wire_frames::{error_code, error_session_id};

#[tokio::test]
async fn resuming_continues_the_conversation_without_showing_its_history_again() -> TestResult {
    let session = open().await?;
    let first = session.prompt("hello").await?;
    assert_eq!(first["result"]["stopReason"], "end_turn", "{first}");
    let closed = call(
        &session.client,
        "session/close",
        json!({"sessionId": session.id}),
    )
    .await?;
    assert!(closed.get("result").is_some(), "{closed}");
    let shown = session.updates().len();

    let reply = call(
        &session.client,
        "session/resume",
        resume_params(&session, &session.id)?,
    )
    .await?;
    assert!(reply.get("result").is_some(), "resuming succeeds: {reply}");
    assert_eq!(
        session.updates().len(),
        shown,
        "resuming shows no history: {:?}",
        session.updates()
    );

    let starts = session.fake.events("start");
    assert_eq!(starts.len(), 2, "a second claude started: {starts:?}");
    assert_eq!(starts[1]["options"]["resume"], session.id.as_str());
    assert!(
        starts[1]["options"].get("session-id").is_none(),
        "no new session id is passed: {}",
        starts[1]
    );
    let sources: Vec<Value> = session
        .fake
        .events("session-start")
        .into_iter()
        .map(|entry| entry["source"].clone())
        .collect();
    assert_eq!(sources, [json!("startup"), json!("resume")]);

    let again = session.prompt("hello").await?;
    assert_eq!(again["result"]["stopReason"], "end_turn", "{again}");
    assert_eq!(
        session.spoken(),
        "Hello from the fake.Hello from the fake.",
        "the new answer is shown once"
    );
    let rows = transcript_rows(&session)?;
    let prompts = rows
        .iter()
        .filter(|row| row["type"] == "user" && row.get("promptId").is_some())
        .count();
    assert_eq!(
        prompts, 2,
        "both runs append to the same transcript: {rows:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn resuming_a_conversation_claude_does_not_have_is_not_found() -> TestResult {
    let session = open().await?;
    let missing = "00000000-0000-4000-8000-000000000001";

    let reply = call(
        &session.client,
        "session/resume",
        resume_params(&session, missing)?,
    )
    .await?;
    assert_eq!(error_code(&reply), Some(-32002), "{reply}");
    assert_eq!(error_session_id(&reply), Some(missing), "{reply}");
    assert!(
        error_message(&reply).contains("no conversation"),
        "the error says Claude Code has no such conversation: {reply}"
    );
    let prompt = call(
        &session.client,
        "session/prompt",
        json!({"sessionId": missing, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;
    assert_eq!(error_code(&prompt), Some(-32002), "{prompt}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// The rows of the session's transcript file, in the order they stand in it.
fn transcript_rows(session: &Session) -> TestResult<Vec<Value>> {
    let path = session
        .fake
        .transcripts
        .join(format!("{}.jsonl", session.id));
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}
