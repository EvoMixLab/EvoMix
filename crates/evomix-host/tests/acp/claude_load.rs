//! Loading a Claude Code session: its history is shown before the response, and once.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{ANSWER, FakeClaude, call, config, error_message};
use crate::claude_session::{Session, load_params, open};
use crate::wire_frames::{error_code, error_session_id};
use crate::wire_harness::WireClient;

#[tokio::test]
async fn loading_shows_the_history_before_the_response_and_once() -> TestResult {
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
    let replayed = &all[shown..];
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
    let texts = |kind: &str| -> Vec<&str> {
        replayed
            .iter()
            .filter(|update| update["sessionUpdate"] == kind)
            .filter_map(|update| update["content"]["text"].as_str())
            .collect()
    };
    assert_eq!(texts("user_message_chunk"), ["think", "use a tool"]);
    assert_eq!(texts("agent_thought_chunk"), ["Let me think."]);
    assert_eq!(texts("agent_message_chunk"), ["The answer is 42.", "Done."]);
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

    let reply = session.prompt("hello").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let all = session.updates();
    let after_load = &all[shown..];
    let answers: String = after_load
        .iter()
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .filter_map(|update| update["content"]["text"].as_str())
        .collect();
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
async fn loading_leaves_out_messages_that_were_taken_back() -> TestResult {
    let fake = FakeClaude::new()?;
    let id = "00000000-0000-4000-8000-0000000000aa";
    write_transcript(&fake, id, &taken_back_rows(id))?;
    let session = load_in(fake, id).await?;

    assert_eq!(session.texts("user_message_chunk"), ["Kept"]);
    assert_eq!(session.texts("agent_message_chunk"), ["Kept answer."]);
    let answer = session
        .updates()
        .into_iter()
        .find(|update| update["sessionUpdate"] == "agent_message_chunk")
        .ok_or("no answer")?;
    assert_eq!(answer["messageId"], "msg_kept");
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

/// Loads the conversation `id` of `fake`'s transcript folder on a new connection.
async fn load_in(fake: FakeClaude, id: &str) -> TestResult<Session> {
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;
    let reply = call(
        &client,
        "session/load",
        json!({"sessionId": id, "cwd": fake.cwd()?, "mcpServers": []}),
    )
    .await?;
    assert!(reply.get("result").is_some(), "loading succeeds: {reply}");
    Ok(Session {
        fake,
        client,
        id: id.to_owned(),
    })
}

fn transcript_path(fake: &FakeClaude, id: &str) -> PathBuf {
    fake.transcripts.join(format!("{id}.jsonl"))
}

fn write_lines(fake: &FakeClaude, id: &str, lines: &[String]) -> TestResult {
    std::fs::write(transcript_path(fake, id), format!("{}\n", lines.join("\n")))?;
    Ok(())
}

fn write_transcript(fake: &FakeClaude, id: &str, rows: &[Value]) -> TestResult {
    let lines: Vec<String> = rows.iter().map(Value::to_string).collect();
    write_lines(fake, id, &lines)
}

fn user_row(id: &str, uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "parentUuid": parent, "sessionId": id,
        "message": {"role": "user", "content": text}})
}

fn assistant_row(
    id: &str,
    uuid: &str,
    parent: Option<&str>,
    message_id: &str,
    content: Value,
) -> Value {
    json!({"type": "assistant", "uuid": uuid, "parentUuid": parent, "sessionId": id,
        "message": {"id": message_id, "model": "claude-fake", "content": content}})
}

fn taken_back_rows(id: &str) -> Vec<Value> {
    vec![
        user_row(id, "u1", None, "Taken back"),
        assistant_row(
            id,
            "a1",
            Some("u1"),
            "msg_old",
            json!([{"type": "text", "text": "Old answer."}]),
        ),
        user_row(id, "u2", None, "Kept"),
        assistant_row(
            id,
            "a2",
            Some("u2"),
            "msg_kept",
            json!([{"type": "text", "text": "Kept answer."}]),
        ),
    ]
}

fn open_call_rows(id: &str) -> Vec<Value> {
    vec![
        user_row(id, "u1", None, "Run it"),
        assistant_row(
            id,
            "a1",
            Some("u1"),
            "msg_1",
            json!([{"type": "tool_use", "id": "toolu_open", "name": "Bash",
                "input": {"command": "sleep 100", "description": "List files"}}]),
        ),
        assistant_row(
            id,
            "a2",
            Some("a1"),
            "msg_2",
            json!([{"type": "tool_use", "id": "toolu_done", "name": "Read",
                "input": {"file_path": "/tmp/read-me.txt"}}]),
        ),
        json!({"type": "user", "uuid": "u2", "parentUuid": "a2", "sessionId": id,
            "message": {"role": "user", "content": [{"type": "tool_result",
                "tool_use_id": "toolu_done", "is_error": false, "content": "ok"}]}}),
    ]
}

fn unreadable_rows(id: &str) -> Vec<String> {
    vec![
        user_row(id, "u1", None, "First").to_string(),
        assistant_row(
            id,
            "a1",
            Some("u1"),
            "msg_1",
            json!([{"type": "text", "text": "Answer."}]),
        )
        .to_string(),
    ]
}
