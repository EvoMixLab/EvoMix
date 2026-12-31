//! Transcript files for `session/load` tests: rows linked like Claude Code links them, and the
//! loading of a session from a file written here.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{FakeClaude, call, config};
use crate::claude_session::Session;
use crate::wire_harness::WireClient;

/// Loads the conversation `id` of `fake`'s transcript folder on a new connection.
pub(crate) async fn load_in(fake: FakeClaude, id: &str) -> TestResult<Session> {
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

pub(crate) fn transcript_path(fake: &FakeClaude, id: &str) -> PathBuf {
    fake.transcripts.join(format!("{id}.jsonl"))
}

pub(crate) fn write_lines(fake: &FakeClaude, id: &str, lines: &[String]) -> TestResult {
    std::fs::write(transcript_path(fake, id), format!("{}\n", lines.join("\n")))?;
    Ok(())
}

pub(crate) fn write_transcript(fake: &FakeClaude, id: &str, rows: &[Value]) -> TestResult {
    let lines: Vec<String> = rows.iter().map(Value::to_string).collect();
    write_lines(fake, id, &lines)
}

pub(crate) fn user_row(id: &str, uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "parentUuid": parent, "sessionId": id,
        "message": {"role": "user", "content": text}})
}

pub(crate) fn assistant_row(
    id: &str,
    uuid: &str,
    parent: Option<&str>,
    message_id: &str,
    content: Value,
) -> Value {
    json!({"type": "assistant", "uuid": uuid, "parentUuid": parent, "sessionId": id,
        "message": {"id": message_id, "model": "claude-fake", "content": content}})
}

/// A conversation whose middle message was taken back: the chain from the last row leads through
/// the first message to the third one, and the second one is not on it.
pub(crate) fn taken_back_rows(id: &str) -> Vec<Value> {
    let text = |text: &str| json!([{"type": "text", "text": text}]);
    vec![
        user_row(id, "u1", None, "First"),
        assistant_row(id, "a1", Some("u1"), "msg_first", text("One.")),
        user_row(id, "u2", Some("a1"), "Taken back"),
        assistant_row(id, "a2", Some("u2"), "msg_old", text("Old answer.")),
        user_row(id, "u3", Some("a1"), "Kept"),
        assistant_row(id, "a3", Some("u3"), "msg_kept", text("Kept answer.")),
    ]
}

pub(crate) fn open_call_rows(id: &str) -> Vec<Value> {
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

pub(crate) fn unreadable_rows(id: &str) -> Vec<String> {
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
