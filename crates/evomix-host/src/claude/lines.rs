//! The lines that Claude Code writes. Only what EvoMix uses is named.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Line {
    ControlRequest {
        request_id: String,
        request: Request,
    },
    ControlResponse {
        response: Response,
    },
    System(System),
    StreamEvent {
        event: StreamEvent,
        /// Set when a subagent wrote the line.
        parent_tool_use_id: Option<String>,
    },
    Assistant(Assistant),
    User(User),
    Result(TurnResult),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
pub struct Request {
    pub subtype: String,
}

#[derive(Deserialize)]
pub struct Response {
    pub subtype: String,
    pub request_id: String,
    pub error: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "subtype", rename_all = "snake_case")]
pub enum System {
    /// Claude Code starts a turn.
    Init {
        session_id: String,
        #[serde(rename = "permissionMode")]
        permission_mode: String,
    },
    /// Claude Code tells the person something.
    Informational {
        content: String,
        /// Set when a hook keeps the person's message from being worked on.
        #[serde(default)]
        prevent_continuation: bool,
    },
    /// Claude Code goes on with another model than the one that was chosen.
    #[serde(alias = "model_refusal_fallback")]
    ModelFallback { content: String },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    MessageStart {
        message: Started,
    },
    ContentBlockDelta {
        delta: Delta,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
pub struct Started {
    pub id: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Delta {
    TextDelta {
        text: String,
    },
    #[serde(other)]
    Other,
}

/// A part of a message that has arrived as a whole.
#[derive(Deserialize)]
pub struct Assistant {
    pub message: Message,
    pub parent_tool_use_id: Option<String>,
    /// Set when the text is an error and not an answer.
    pub error: Option<String>,
}

#[derive(Deserialize)]
pub struct Message {
    pub id: String,
    pub content: Vec<Block>,
}

#[derive(Deserialize)]
pub struct User {
    pub message: UserMessage,
}

#[derive(Deserialize)]
pub struct UserMessage {
    pub content: Content,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Content {
    /// A note that Claude Code writes to itself.
    #[expect(dead_code, reason = "only its type matters")]
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: Option<ToolOutput>,
        #[serde(default)]
        is_error: bool,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum ToolOutput {
    Text(String),
    Parts(Vec<Part>),
}

#[derive(Deserialize)]
pub struct Part {
    #[serde(rename = "type")]
    pub kind: String,
    /// Only a part of the kind `text` has it.
    pub text: Option<String>,
}

/// The end of a turn.
#[derive(Deserialize)]
pub struct TurnResult {
    pub subtype: String,
    pub is_error: bool,
    /// The last text of the turn, which can be an answer even when something went wrong.
    pub result: Option<String>,
    pub errors: Option<Vec<String>>,
    /// The only trace of a hook that ended the turn early, which does not count as an error.
    pub terminal_reason: Option<String>,
    /// Left out when it fails before a turn. Its `usage` would leave out what subagents used.
    pub model_usage_since_last_result: Option<HashMap<String, Tokens>>,
}

/// What one model used.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
}
