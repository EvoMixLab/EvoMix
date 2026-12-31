//! A loaded conversation as session updates, in the shape the live session sends them.

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, ContentChunk, MessageId, SessionUpdate, TextContent, ToolCall,
    ToolCallContent, ToolCallLocation, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
};
use serde_json::Value;

use crate::acp::tools::tool_kind_and_title;
use crate::claude_pty::transcript::{Block, Record, ToolResult};

/// What closes a call without a result when the replay ends: its turn was cut off, or the line
/// with the result could not be read.
pub(crate) const NOT_COMPLETED: &str = "Not completed";

/// The updates that show the conversation `records` hold, in their order, with every call that
/// has no result closed as failed.
pub(crate) fn updates(records: &[Record]) -> Vec<SessionUpdate> {
    let mut replay = Replay::default();
    for record in records {
        match record {
            Record::User { text, .. } => replay.user(text),
            Record::Assistant {
                message_id, blocks, ..
            } => replay.assistant(message_id, blocks),
            Record::ToolResults { results, text, .. } => {
                if let Some(text) = text {
                    replay.user(text);
                }
                for result in results {
                    replay.result(result);
                }
            }
            Record::Prompt { .. } | Record::TurnEnd(_) | Record::FailedMcpServers(_) => {}
        }
    }
    replay.close_open();
    replay.updates
}

#[derive(Default)]
struct Replay {
    updates: Vec<SessionUpdate>,
    /// The calls announced and not closed yet, in the order they were announced.
    open: Vec<String>,
}

impl Replay {
    fn user(&mut self, text: &str) {
        self.updates
            .push(SessionUpdate::UserMessageChunk(text_chunk(text)));
    }

    fn assistant(&mut self, message_id: &str, blocks: &[Block]) {
        for block in blocks {
            match block {
                Block::Text(text) => {
                    let chunk = text_chunk(text).message_id(MessageId::new(message_id.to_owned()));
                    self.updates.push(SessionUpdate::AgentMessageChunk(chunk));
                }
                Block::Thinking(text) => self
                    .updates
                    .push(SessionUpdate::AgentThoughtChunk(text_chunk(text))),
                Block::ToolUse(tool) => self.tool_use(&tool.id, &tool.name, &tool.input),
                Block::ToolResult(result) => self.result(result),
                Block::Other(kind) => {
                    let chunk = text_chunk(&format!("[{kind}]"))
                        .message_id(MessageId::new(message_id.to_owned()));
                    self.updates.push(SessionUpdate::AgentMessageChunk(chunk));
                }
            }
        }
    }

    fn tool_use(&mut self, id: &str, name: &str, input: &Value) {
        let (kind, title) = tool_kind_and_title(name, input);
        let mut call = ToolCall::new(id.to_owned(), title)
            .name(Some(name.to_owned()))
            .kind(kind)
            .status(ToolCallStatus::Pending)
            .raw_input(Some(input.clone()));
        let locations = tool_locations(input);
        if !locations.is_empty() {
            call = call.locations(locations);
        }
        self.updates.push(SessionUpdate::ToolCall(call));
        self.open.push(id.to_owned());
    }

    /// Closes a call that was announced. A result for a call that was never announced is left
    /// out, as the live session leaves it out.
    fn result(&mut self, result: &ToolResult) {
        let Some(index) = self.open.iter().position(|id| *id == result.tool_use_id) else {
            return;
        };
        self.open.remove(index);
        let status = if result.is_error {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        };
        self.updates
            .push(completion(&result.tool_use_id, status, &result.text));
    }

    fn close_open(&mut self) {
        for id in std::mem::take(&mut self.open) {
            self.updates
                .push(completion(&id, ToolCallStatus::Failed, NOT_COMPLETED));
        }
    }
}

fn text_chunk(text: &str) -> ContentChunk {
    ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
}

fn completion(id: &str, status: ToolCallStatus, text: &str) -> SessionUpdate {
    let mut fields = ToolCallUpdateFields::new().status(Some(status));
    if !text.is_empty() {
        fields = fields.content(Some(vec![ToolCallContent::Content(Content::new(
            ContentBlock::Text(TextContent::new(text)),
        ))]));
    }
    SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(id.to_owned(), fields))
}

/// The file a tool call names, as the live session gives it to the client.
fn tool_locations(input: &Value) -> Vec<ToolCallLocation> {
    input
        .get("file_path")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map(|path| vec![ToolCallLocation::new(path.to_owned())])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use agent_client_protocol::v1::schema::ToolKind;
    use serde_json::json;

    use super::*;
    use crate::claude_pty::transcript::ToolUse;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn shown(records: &[Record]) -> Result<Vec<Value>, serde_json::Error> {
        updates(records).iter().map(serde_json::to_value).collect()
    }

    fn assistant(message_id: &str, blocks: Vec<Block>) -> Record {
        Record::Assistant {
            uuid: "a1".to_owned(),
            message_id: message_id.to_owned(),
            blocks,
        }
    }

    fn tool_use(id: &str) -> Block {
        Block::ToolUse(ToolUse {
            id: id.to_owned(),
            name: "Read".to_owned(),
            input: json!({"file_path": "/tmp/read-me.txt"}),
        })
    }

    fn result(tool_use_id: &str, is_error: bool, text: &str) -> ToolResult {
        ToolResult {
            tool_use_id: tool_use_id.to_owned(),
            is_error,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_conversation_replays_in_order_with_the_message_id_of_each_answer() -> TestResult {
        let records = vec![
            Record::User {
                uuid: "u1".to_owned(),
                text: "Hello".to_owned(),
            },
            assistant(
                "msg_1",
                vec![
                    Block::Thinking("A thought.".to_owned()),
                    Block::Text("Hi.".to_owned()),
                ],
            ),
        ];
        let values = shown(&records)?;

        assert_eq!(values[0]["sessionUpdate"], "user_message_chunk");
        assert_eq!(values[0]["content"]["text"], "Hello");
        assert_eq!(values[1]["sessionUpdate"], "agent_thought_chunk");
        assert_eq!(values[1]["content"]["text"], "A thought.");
        assert_eq!(values[2]["sessionUpdate"], "agent_message_chunk");
        assert_eq!(values[2]["content"]["text"], "Hi.");
        assert_eq!(values[2]["messageId"], "msg_1");
        Ok(())
    }

    #[test]
    fn a_tool_call_is_announced_like_the_live_session_and_closed_by_its_result() -> TestResult {
        let records = vec![
            assistant("msg_1", vec![tool_use("toolu_1")]),
            Record::ToolResults {
                uuid: "u1".to_owned(),
                results: vec![result("toolu_1", false, "the file text")],
                text: None,
            },
        ];
        // The outgoing layer pins the default `pending` status and `other` kind on the wire.
        let updates = updates(&records);
        let SessionUpdate::ToolCall(call) = &updates[0] else {
            panic!("the first update is not a tool call");
        };
        assert_eq!(call.tool_call_id.0.to_string(), "toolu_1");
        assert_eq!(call.status, ToolCallStatus::Pending);
        assert_eq!(call.kind, ToolKind::Read);
        let values = shown(&records)?;

        assert_eq!(values[0]["sessionUpdate"], "tool_call");
        assert_eq!(values[0]["toolCallId"], "toolu_1");
        assert_eq!(values[0]["title"], "/tmp/read-me.txt");
        assert_eq!(values[0]["rawInput"]["file_path"], "/tmp/read-me.txt");
        assert_eq!(values[0]["locations"][0]["path"], "/tmp/read-me.txt");
        assert_eq!(values[1]["sessionUpdate"], "tool_call_update");
        assert_eq!(values[1]["toolCallId"], "toolu_1");
        assert_eq!(values[1]["status"], "completed");
        assert_eq!(values[1]["content"][0]["content"]["text"], "the file text");
        Ok(())
    }

    #[test]
    fn a_call_without_a_result_is_closed_as_failed_when_the_replay_ends() -> TestResult {
        let records = vec![
            assistant("msg_1", vec![tool_use("toolu_1")]),
            Record::ToolResults {
                uuid: "u1".to_owned(),
                results: vec![result("toolu_1", true, "denied")],
                text: None,
            },
            assistant("msg_2", vec![tool_use("toolu_2")]),
        ];
        let values = shown(&records)?;

        assert_eq!(values[1]["status"], "failed");
        assert_eq!(values[1]["content"][0]["content"]["text"], "denied");
        assert_eq!(values[3]["sessionUpdate"], "tool_call_update");
        assert_eq!(values[3]["toolCallId"], "toolu_2");
        assert_eq!(values[3]["status"], "failed");
        assert_eq!(values[3]["content"][0]["content"]["text"], NOT_COMPLETED);
        Ok(())
    }

    #[test]
    fn a_result_for_a_call_that_was_never_announced_is_left_out() -> TestResult {
        let records = vec![Record::ToolResults {
            uuid: "u1".to_owned(),
            results: vec![result("toolu_9", false, "orphan")],
            text: None,
        }];
        assert!(shown(&records)?.is_empty());
        Ok(())
    }

    #[test]
    fn the_text_of_a_row_with_tool_results_is_a_user_chunk() -> TestResult {
        let records = vec![Record::ToolResults {
            uuid: "u1".to_owned(),
            results: vec![result("toolu_9", false, "orphan")],
            text: Some("And also this.".to_owned()),
        }];
        let values = shown(&records)?;

        assert_eq!(values.len(), 1);
        assert_eq!(values[0]["sessionUpdate"], "user_message_chunk");
        assert_eq!(values[0]["content"]["text"], "And also this.");
        Ok(())
    }
}
