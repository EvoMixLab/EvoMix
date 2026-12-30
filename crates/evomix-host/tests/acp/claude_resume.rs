//! Resuming a Claude Code session: Claude Code continues the conversation it keeps.

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{call, error_message};
use crate::claude_session::{Session, open, resume_params};
use crate::wire_frames::{error_code, error_session_id};

/// Opens a session, sends one message, closes it and resumes it on the same connection. Returns
/// the session and the number of updates shown before the resume.
async fn resumed() -> TestResult<(Session, usize)> {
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
    Ok((session, shown))
}

#[tokio::test]
async fn resuming_starts_claude_code_with_the_resume_option_and_shows_no_history() -> TestResult {
    let (session, shown) = resumed().await?;

    assert_eq!(session.updates().len(), shown, "resuming shows no history");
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
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_prompt_after_resume_appends_to_the_same_transcript() -> TestResult {
    let (session, _) = resumed().await?;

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
async fn resuming_skips_the_history_when_claude_code_replaces_the_transcript() -> TestResult {
    let (session, shown) = resumed().await?;

    let reply = session.prompt("rewrite transcript").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let all = session.updates();
    let chunks: Vec<&Value> = all[shown..]
        .iter()
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .collect();
    assert!(!chunks.is_empty(), "{:?}", &all[shown..]);
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk["messageId"] == "display-hello-1"),
        "the rows before the resume are not shown again: {chunks:?}"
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
