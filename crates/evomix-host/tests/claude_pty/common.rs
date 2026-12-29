//! Helpers shared by the tests that build lines of a transcript.

use serde_json::{Value, json};

use crate::claude_pty::transcript::{Record, Transcript};

pub fn take(transcript: &mut Transcript, line: &Value) -> Option<Record> {
    match transcript.take(line.to_string().as_bytes()) {
        Ok(record) => record,
        Err(error) => panic!("unreadable line: {}", error.message),
    }
}

pub fn user(uuid: &str, content: Value) -> Value {
    json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": content}})
}

pub fn assistant(uuid: &str, content: Value, usage: Value) -> Value {
    json!({
        "type": "assistant",
        "uuid": uuid,
        "message": {"id": "msg_1", "role": "assistant", "model": "claude-test",
            "content": content, "usage": usage},
    })
}
