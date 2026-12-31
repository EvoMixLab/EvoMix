//! Loading a Claude Code session: its history is shown before the response, and once.

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{ANSWER, FakeClaude, call, config, error_kind, error_message};
use crate::claude_session::{Session, load_params, open};
use crate::claude_transcript::{
    load_in, open_call_rows, taken_back_rows, unreadable_rows, write_lines, write_transcript,
};
use crate::wire_frames::{error_code, error_session_id};
use crate::wire_harness::WireClient;

/// Opens a session, runs two prompts and loads it again on the same connection. Returns the
/// session, the number of updates shown before the load, and the load's request id.
async fn reopened() -> TestResult<(Session, usize, Value)> {
    let session = open().await?;
    session.prompt("think").await?;
    session.prompt("use a tool").await?;
    let closed = call(
        &session.client,
        "session/close",
        json!({"sessionId": session.id}),
    )
    .await?;
    assert!(closed.get("result").is_some(), "{closed}");
    let shown = session.updates().len();
    let pending = session
        .client
        .start_call("session/load", load_params(&session, &session.id)?)
        .await?;
    let request_id = pending.id();
    let reply = pending.wait_within(ANSWER).await?;
    assert!(reply.get("result").is_some(), "loading succeeds: {reply}");
    Ok((session, shown, request_id))
}

fn texts<'a>(updates: &'a [Value], kind: &str) -> Vec<&'a str> {
    updates
        .iter()
        .filter(|update| update["sessionUpdate"] == kind)
        .filter_map(|update| update["content"]["text"].as_str())
        .collect()
}

/// What the two prompts of [`reopened`] wrote in the transcript, in the shape the live session
/// sends it.
fn assert_replayed(replayed: &[Value]) {
    let kinds: Vec<&str> = replayed
        .iter()
        .filter_map(|update| update["sessionUpdate"].as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "user_message_chunk",
            "agent_thought_chunk",
            "agent_message_chunk",
            "user_message_chunk",
            "tool_call",
            "tool_call_update",
            "agent_message_chunk",
        ],
        "{replayed:?}"
    );
    assert_eq!(
        texts(replayed, "user_message_chunk"),
        ["think", "use a tool"]
    );
    assert_eq!(texts(replayed, "agent_thought_chunk"), ["Let me think."]);
    assert_eq!(
        texts(replayed, "agent_message_chunk"),
        ["The answer is 42.", "Done."]
    );
    assert_eq!(replayed[2]["messageId"], "msg_think_1");
    assert_eq!(replayed[6]["messageId"], "msg_tool_2");
    let tool_call = &replayed[4];
    assert_eq!(tool_call["toolCallId"], "toolu_1");
    assert_eq!(tool_call["title"], "/tmp/read-me.txt");
    assert_eq!(tool_call["kind"], "read");
    assert_eq!(tool_call["rawInput"]["file_path"], "/tmp/read-me.txt");
    assert_eq!(replayed[5]["toolCallId"], "toolu_1");
    assert_eq!(replayed[5]["status"], "completed");
    assert_eq!(
        replayed[5]["content"][0]["content"]["text"],
        "the file text"
    );
}

#[tokio::test]
async fn loading_shows_the_history_before_the_response() -> TestResult {
    let (session, shown, request_id) = reopened().await?;

    let lines = session.client.raw_lines();
    let response_at = lines
        .iter()
        .position(|line| {
            serde_json::from_str::<Value>(line).is_ok_and(|frame| {
                frame.get("id") == Some(&request_id) && frame.get("result").is_some()
            })
        })
        .ok_or("the response line is missing")?;
    let after = lines[response_at..]
        .iter()
        .filter(|line| line.contains("\"session/update\""))
        .count();
    assert_eq!(after, 0, "the history comes before the response");

    let all = session.updates();
    assert_replayed(&all[shown..]);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_prompt_after_load_goes_on_without_showing_the_history_again() -> TestResult {
    let (session, shown, _) = reopened().await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let all = session.updates();
    let after_load = &all[shown..];
    let answers = texts(after_load, "agent_message_chunk").concat();
    assert_eq!(
        answers, "The answer is 42.Done.Hello from the fake.",
        "nothing of the history is shown twice: {after_load:?}"
    );
    let new_answer = after_load.last().ok_or("no new answer")?;
    assert_eq!(new_answer["sessionUpdate"], "agent_message_chunk");
    assert_eq!(
        new_answer["messageId"], "display-hello-1",
        "the new answer is the one Claude Code showed, not the one in the record"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn loading_leaves_out_a_message_that_was_taken_back() -> TestResult {
    let fake = FakeClaude::new()?;
    let id = "00000000-0000-4000-8000-0000000000aa";
    write_transcript(&fake, id, &taken_back_rows(id))?;
    let session = load_in(fake, id).await?;

    assert_eq!(session.texts("user_message_chunk"), ["First", "Kept"]);
    assert_eq!(
        session.texts("agent_message_chunk"),
        ["One.", "Kept answer."]
    );
    let ids: Vec<String> = session
        .updates()
        .iter()
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .filter_map(|update| update["messageId"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(ids, ["msg_first", "msg_kept"]);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn loading_closes_calls_without_a_result_as_failed() -> TestResult {
    let fake = FakeClaude::new()?;
    let id = "00000000-0000-4000-8000-0000000000bb";
    write_transcript(&fake, id, &open_call_rows(id))?;
    let session = load_in(fake, id).await?;

    let updates = session.updates();
    let kinds: Vec<&str> = updates
        .iter()
        .filter_map(|update| update["sessionUpdate"].as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "user_message_chunk",
            "tool_call",
            "tool_call",
            "tool_call_update",
            "tool_call_update",
        ],
        "{updates:?}"
    );
    assert_eq!(updates[1]["toolCallId"], "toolu_open");
    assert_eq!(updates[1]["title"], "List files");
    assert_eq!(updates[2]["toolCallId"], "toolu_done");
    assert_eq!(updates[3]["toolCallId"], "toolu_done");
    assert_eq!(updates[3]["status"], "completed");
    assert_eq!(updates[4]["toolCallId"], "toolu_open");
    assert_eq!(updates[4]["status"], "failed");
    assert_eq!(updates[4]["content"][0]["content"]["text"], "Not completed");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn loading_leaves_out_a_line_it_cannot_read_and_shows_the_rest() -> TestResult {
    let fake = FakeClaude::new()?;
    let id = "00000000-0000-4000-8000-0000000000cc";
    let mut rows = unreadable_rows(id);
    rows.insert(1, "{this line cannot be read".to_owned());
    write_lines(&fake, id, &rows)?;
    let session = load_in(fake, id).await?;

    assert_eq!(session.texts("user_message_chunk"), ["First"]);
    assert_eq!(session.texts("agent_message_chunk"), ["Answer."]);
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// Loads a conversation whose transcript is changed right after Claude Code's start hook.
async fn load_with_transcript_changed(how: &str) -> TestResult<Value> {
    let fake = FakeClaude::new()?;
    let id = "00000000-0000-4000-8000-0000000000cd";
    write_lines(&fake, id, &unreadable_rows(id))?;
    let client = WireClient::start_with(
        fake.driver_with(&[("FAKE_CLAUDE_TRANSCRIPT_AFTER_START", how)]),
        config(),
    );
    client.initialize().await?;
    let reply = call(
        &client,
        "session/load",
        json!({"sessionId": id, "cwd": fake.cwd()?, "mcpServers": []}),
    )
    .await?;
    client.shutdown_and_join().await??;
    Ok(reply)
}

#[tokio::test]
async fn a_transcript_replaced_at_start_fails_the_load() -> TestResult {
    let reply = load_with_transcript_changed("replace").await?;

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("transcript_unreadable"), "{reply}");
    let message = error_message(&reply);
    assert!(message.contains("replaced"), "{message}");
    assert!(
        message.contains("Close the session and open it again"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn a_transcript_shorter_than_at_start_fails_the_load() -> TestResult {
    let reply = load_with_transcript_changed("truncate").await?;

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("transcript_unreadable"), "{reply}");
    assert!(
        error_message(&reply).contains("shorter than the rows already read"),
        "{reply}"
    );
    Ok(())
}

#[tokio::test]
async fn a_transcript_missing_at_start_fails_the_load() -> TestResult {
    let reply = load_with_transcript_changed("delete").await?;

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("transcript_unreadable"), "{reply}");
    assert!(
        error_message(&reply).contains("Close the session and open it again"),
        "{reply}"
    );
    Ok(())
}

#[tokio::test]
async fn loading_a_conversation_claude_does_not_have_is_not_found() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;
    let missing = "00000000-0000-4000-8000-000000000001";

    let reply = call(
        &client,
        "session/load",
        json!({"sessionId": missing, "cwd": fake.cwd()?, "mcpServers": []}),
    )
    .await?;
    assert_eq!(error_code(&reply), Some(-32002), "{reply}");
    assert_eq!(error_session_id(&reply), Some(missing), "{reply}");
    assert!(
        error_message(&reply).contains("no conversation"),
        "the error says Claude Code has no such conversation: {reply}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
