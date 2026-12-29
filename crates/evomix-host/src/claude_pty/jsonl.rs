//! The shapes of the lines in a Claude Code transcript, as far as this crate reads them.
//!
//! The top-level keys of a transcript line are camelCase (`isSidechain`, `interruptedMessageId`,
//! `rowSource`, `isMeta`), while the hook bodies use snake_case; the keys inside `message` are the
//! Anthropic API's own.

use serde::Deserialize;
use serde_json::Value;

/// A line of the transcript, of the kinds that matter here.
#[derive(Deserialize)]
#[serde(tag = "type")]
pub(super) enum Raw {
    #[serde(rename = "user")]
    User(RawUser),
    #[serde(rename = "assistant")]
    Assistant(RawAssistant),
    /// Everything else, such as `api-request-blob`, which repeats content in another shape, and
    /// `attachment` rows, which carry metadata. Prompts typed while Claude works are queued as
    /// `queued_command` attachments and are not read yet.
    #[serde(other)]
    Other,
}

/// The `type` of a line, read first so that a line of another kind than `user` or `assistant` is
/// not parsed whole: an `api-request-blob` line repeats a whole request.
#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    kind: String,
}

impl Raw {
    /// Reads a line of the transcript; a line of another kind than `user` or `assistant` becomes
    /// `Raw::Other` without being parsed further.
    pub(super) fn from_slice(line: &[u8]) -> Result<Self, serde_json::Error> {
        if !is_conversation(&serde_json::from_slice::<Kind>(line)?.kind) {
            return Ok(Raw::Other);
        }
        serde_json::from_slice(line)
    }

    pub(super) fn from_str(line: &str) -> Result<Self, serde_json::Error> {
        if !is_conversation(&serde_json::from_str::<Kind>(line)?.kind) {
            return Ok(Raw::Other);
        }
        serde_json::from_str(line)
    }
}

fn is_conversation(kind: &str) -> bool {
    matches!(kind, "user" | "assistant")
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
    /// Whether the line is something the person wrote, and not a line that Claude Code put in
    /// the conversation itself: the mark of an interrupted turn (`rowSource: "harness"`), an
    /// injected reminder (`isMeta`), the echo of a shell command run with `!` (`rowSource:
    /// "local"`), the summary of a compaction, or a line whose `origin.kind` is anything other
    /// than `human` (a notice from a channel, a peer, a background task or a coordinator).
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
    /// Whether Claude Code wrote the line itself rather than the model. The model can write the
    /// same text, so only the model name tells them apart.
    pub(super) fn is_synthetic(&self) -> bool {
        self.message.model == "<synthetic>"
    }
}

#[derive(Deserialize)]
pub(super) struct RawAssistantMessage {
    #[serde(default)]
    pub(super) id: String,
    #[serde(default)]
    pub(super) model: String,
    #[serde(default)]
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

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum RawBlock {
    Text {
        text: String,
    },
    Thinking {
        thinking: String,
    },
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: Option<ToolResultContent>,
        /// A result can carry `null` here; it is not an error then.
        #[serde(default)]
        is_error: Option<bool>,
    },
    Image,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum ToolResultContent {
    Text(String),
    Parts(Vec<Part>),
}

#[derive(Deserialize)]
pub(super) struct Part {
    #[serde(rename = "type")]
    pub(super) kind: String,
    pub(super) text: Option<String>,
}
