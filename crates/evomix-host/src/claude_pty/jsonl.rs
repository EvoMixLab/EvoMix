//! The shapes of the lines in a Claude Code transcript, as far as this crate reads them.
//!
//! The top-level keys of a transcript line are camelCase (`isSidechain`, `interruptedMessageId`,
//! `rowSource`, `isMeta`), while the hook bodies use snake_case; the keys inside `message` are the
//! Anthropic API's own.

use serde::Deserialize;
use serde_json::{Map, Value};

/// A line of the transcript, of the kinds that matter here.
#[derive(Deserialize)]
#[serde(tag = "type")]
pub(super) enum RawLine {
    #[serde(rename = "user")]
    User(RawUser),
    #[serde(rename = "assistant")]
    Assistant(RawAssistant),
    #[serde(rename = "system")]
    System(RawSystem),
    #[serde(rename = "attachment")]
    Attachment(RawAttachment),
    /// Everything else: `api-request-blob` and other internal kinds.
    #[serde(other)]
    Other,
}

/// The `type` of a line, read first so that a line other than `user` or `assistant` is not parsed
/// whole (an `api-request-blob` line repeats a whole request), and read as a value so that a line
/// without a string `type` is no error.
#[derive(Deserialize)]
struct LineKind {
    #[serde(rename = "type")]
    kind: Option<Value>,
}

impl RawLine {
    pub(super) fn from_slice(line: &[u8]) -> Result<Self, serde_json::Error> {
        if !is_conversation(serde_json::from_slice::<LineKind>(line)?.kind.as_ref()) {
            return Ok(RawLine::Other);
        }
        serde_json::from_slice(line)
    }

    pub(super) fn from_str(line: &str) -> Result<Self, serde_json::Error> {
        if !is_conversation(serde_json::from_str::<LineKind>(line)?.kind.as_ref()) {
            return Ok(RawLine::Other);
        }
        serde_json::from_str(line)
    }
}

fn is_conversation(kind: Option<&Value>) -> bool {
    matches!(
        kind.and_then(Value::as_str),
        Some("user" | "assistant" | "system" | "attachment")
    )
}

/// An `attachment` row. Only `deferred_tools_delta` matters here: it names the MCP servers that
/// did not connect. The body stays a value, so an attachment of another shape never makes the
/// line unreadable.
#[derive(Deserialize)]
pub(super) struct RawAttachment {
    #[serde(default)]
    pub(super) attachment: Option<Value>,
}

/// A `system` row; only `turn_duration` matters here, the row that ends a turn that Claude
/// finished. The fields are optional so that any other `system` row stays readable.
#[derive(Deserialize)]
pub(super) struct RawSystem {
    #[serde(default)]
    pub(super) subtype: Option<String>,
    #[serde(default)]
    pub(super) uuid: Option<String>,
    #[serde(default, rename = "isSidechain")]
    pub(super) is_sidechain: Option<bool>,
}

#[derive(Deserialize)]
pub(super) struct RawUser {
    pub(super) uuid: String,
    pub(super) message: RawUserMessage,
    /// `true` on lines of a side agent that a task runs.
    #[serde(default, rename = "isSidechain")]
    pub(super) is_sidechain: Option<bool>,
    /// Set on the mark that Claude Code writes when a turn is interrupted.
    #[serde(default, rename = "interruptedMessageId")]
    interrupted_message_id: Option<String>,
    /// Set on lines that Claude Code wrote itself: `harness` for the marks of a turn, `local` for
    /// the echo of a shell command the person ran with `!`.
    #[serde(default, rename = "rowSource")]
    row_source: Option<String>,
    /// Set on lines that Claude Code injects into the conversation.
    #[serde(default, rename = "isMeta")]
    is_meta: Option<bool>,
    /// Set on the summary that Claude Code writes when the conversation is compacted.
    #[serde(default, rename = "isCompactSummary")]
    is_compact_summary: Option<bool>,
    /// Where a line came from when Claude Code put it in the conversation itself.
    #[serde(default)]
    origin: Option<RawOrigin>,
}

#[derive(Deserialize)]
pub(super) struct RawOrigin {
    #[serde(default)]
    pub(super) kind: Option<String>,
}

impl RawUser {
    /// Whether the line is something the person wrote, not text Claude Code put in the
    /// conversation itself (`rowSource`, `isMeta`, `isCompactSummary`, `interruptedMessageId`,
    /// another `origin.kind`).
    /// Whether the line is the mark of a stopped turn: `rowSource: "harness"` and no `isMeta`.
    /// The feedback of a `Stop` hook has the same source but also `isMeta: true`.
    pub(super) fn is_harness_marker(&self) -> bool {
        self.row_source.as_deref() == Some("harness") && self.is_meta != Some(true)
    }

    /// The `origin.kind` of the row, when it has one.
    pub(super) fn origin_kind(&self) -> Option<&str> {
        self.origin
            .as_ref()
            .and_then(|origin| origin.kind.as_deref())
    }

    pub(super) fn is_person(&self) -> bool {
        self.interrupted_message_id.is_none()
            && self.row_source.is_none()
            && self.is_meta != Some(true)
            && self.is_compact_summary != Some(true)
            && self
                .origin
                .as_ref()
                .is_none_or(|origin| origin.kind.as_deref() == Some("human"))
    }
}

#[derive(Deserialize)]
pub(super) struct RawUserMessage {
    pub(super) content: UserContent,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum UserContent {
    Text(String),
    Blocks(Vec<RawBlock>),
}

#[derive(Deserialize)]
pub(super) struct RawAssistant {
    pub(super) uuid: String,
    pub(super) message: RawAssistantMessage,
    /// `true` on lines of a side agent that a task runs.
    #[serde(default, rename = "isSidechain")]
    pub(super) is_sidechain: Option<bool>,
    /// Set on the error message that an API failure puts in the conversation.
    #[serde(default, rename = "isApiErrorMessage")]
    pub(super) is_api_error_message: Option<bool>,
}

impl RawAssistant {
    /// Whether Claude Code wrote the line itself rather than the model: the model can write the
    /// same text, so only the model name tells them apart.
    pub(super) fn is_synthetic(&self) -> bool {
        self.message.model == "<synthetic>"
    }
}

#[derive(Deserialize)]
pub(super) struct RawAssistantMessage {
    pub(super) id: String,
    pub(super) model: String,
    pub(super) content: Vec<RawBlock>,
    pub(super) usage: Option<RawUsage>,
}

/// The fields are optional: a number that Claude Code writes as `null` leaves the line readable
/// instead of losing the whole message.
#[derive(Deserialize)]
pub(super) struct RawUsage {
    #[serde(default)]
    pub(super) input_tokens: Option<u64>,
    #[serde(default)]
    pub(super) cache_creation_input_tokens: Option<u64>,
    #[serde(default)]
    pub(super) cache_read_input_tokens: Option<u64>,
    #[serde(default)]
    pub(super) output_tokens: Option<u64>,
}

/// One block of a message: its type, which is kept for kinds this crate does not know, and the
/// other fields as they are, read by kind in `blocks.rs`.
#[derive(Deserialize)]
pub(super) struct RawBlock {
    #[serde(rename = "type")]
    pub(super) kind: String,
    #[serde(flatten)]
    pub(super) fields: Map<String, Value>,
}
