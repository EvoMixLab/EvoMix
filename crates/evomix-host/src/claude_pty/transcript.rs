//! The transcript that Claude Code writes for a session: one JSON object per line.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::blocks::{Row, assistant_block, user_blocks};
use super::jsonl::{
    RawAssistant, RawAttachment, RawLine, RawSystem, RawUsage, RawUser, UserContent,
};
use super::pasted::unwrap_pasted;
pub use super::unreadable::Unreadable;
use super::unreadable::parse;

/// Reads the lines of a transcript and keeps every line that matters once.
#[derive(Default)]
pub struct Transcript {
    /// The identifiers of the lines that were taken already.
    seen: HashSet<String>,
    /// The identifiers of the tool calls that were taken already.
    seen_tools: HashSet<String>,
    /// The identifiers of the tool results that were taken already.
    seen_results: HashSet<String>,
    /// The latest usage of each message, from its last line so far.
    usages: HashMap<String, Usage>,
    /// The MCP servers that were reported as failed already: every row repeats all of them.
    seen_failed_servers: HashSet<String>,
}

/// One line of the transcript that matters: one that the person or the assistant wrote.
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    /// What the person wrote; `session/load` replays it, and a live turn does not echo it.
    User { uuid: String, text: String },
    /// A `user` row that Claude Code wrote itself, such as a background task notification: it
    /// starts a turn's text like the person's message, but `session/load` does not replay it.
    Prompt { uuid: String },
    /// What the assistant wrote, thought, or called in one message.
    Assistant {
        /// The row's identifier: the join key with the streaming hooks, whose `message_id` is a
        /// CC UUID, not the API `message.id`.
        uuid: String,
        /// The API `message.id`, which the lines of one message share.
        message_id: String,
        blocks: Vec<Block>,
    },
    /// What the tools returned, and the text that the person wrote in the same line, if any.
    ToolResults {
        uuid: String,
        results: Vec<ToolResult>,
        text: Option<String>,
    },
    /// The last row of a turn, after the `user` row of its message: everything the turn wrote
    /// stands before it, and nothing after it.
    TurnEnd(RowEnd),
    /// MCP servers that did not connect, from a `deferred_tools_delta` attachment. Each server
    /// is reported once, though every such row repeats all failed servers.
    FailedMcpServers(Vec<FailedMcpServer>),
}

/// An MCP server that did not connect, as the transcript names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedMcpServer {
    pub name: String,
    pub error_code: Option<String>,
    pub error: Option<String>,
}

/// The row that ends a turn, one kind for each way a turn ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowEnd {
    /// A `system` row with `subtype: "turn_duration"`: Claude has finished.
    Stop,
    /// An `assistant` row with `isApiErrorMessage`: the turn ended with an error.
    Error,
    /// A `user` row with `rowSource: "harness"` and without `isMeta`: the turn was stopped.
    Interrupt,
}

/// One block of an assistant message.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(String),
    Thinking(String),
    ToolUse(ToolUse),
    ToolResult(ToolResult),
    /// A block of another type, with that type's name; it is shown in brackets.
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub tool_use_id: String,
    pub is_error: bool,
    pub text: String,
}

/// What one assistant message used, as Claude Code writes it: every line of a message repeats
/// the usage of the whole message so far, so `Transcript::usage_of` keeps the last one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub output_tokens: u64,
}

impl Transcript {
    /// What one line of the transcript holds, unless it is not new, does not matter, or is text
    /// Claude Code wrote itself; a line that cannot be read, or holds a block that cannot be
    /// read, is an error for the whole line.
    pub fn take(&mut self, line: &[u8]) -> Result<Option<Record>, Unreadable> {
        if line.trim_ascii().is_empty() {
            return Ok(None);
        }
        match parse(line)? {
            RawLine::User(user) => {
                if user.is_sidechain == Some(true) {
                    return Ok(None);
                }
                self.user_record(user)
            }
            RawLine::Assistant(assistant) => self.assistant_record(assistant),
            RawLine::System(system) => Ok(self.system_record(system)),
            RawLine::Attachment(attachment) => Ok(self.attachment_record(attachment)),
            RawLine::Other => Ok(None),
        }
    }

    /// The usage of a message from its last readable line so far; summing its lines would count
    /// it twice, and a line left out as unreadable leaves the count at the line before it.
    pub fn usage_of(&self, message_id: &str) -> Option<Usage> {
        self.usages.get(message_id).copied()
    }

    fn system_record(&mut self, system: RawSystem) -> Option<Record> {
        if system.is_sidechain == Some(true) || system.subtype.as_deref() != Some("turn_duration") {
            return None;
        }
        if let Some(uuid) = system.uuid
            && !self.seen.insert(uuid)
        {
            return None;
        }
        Some(Record::TurnEnd(RowEnd::Stop))
    }

    fn attachment_record(&mut self, attachment: RawAttachment) -> Option<Record> {
        let body = attachment.attachment?;
        if body.get("type").and_then(Value::as_str) != Some("deferred_tools_delta") {
            return None;
        }
        let failed: Vec<FailedMcpServer> = body
            .get("failedMcpServers")
            .and_then(Value::as_array)?
            .iter()
            .filter_map(|server| {
                let name = server.get("name").and_then(Value::as_str)?;
                if name.is_empty() || !self.seen_failed_servers.insert(name.to_owned()) {
                    return None;
                }
                let text = |key: &str| server.get(key).and_then(Value::as_str).map(str::to_owned);
                Some(FailedMcpServer {
                    name: name.to_owned(),
                    error_code: text("errorCode"),
                    error: text("error"),
                })
            })
            .collect();
        (!failed.is_empty()).then_some(Record::FailedMcpServers(failed))
    }

    fn assistant_record(&mut self, assistant: RawAssistant) -> Result<Option<Record>, Unreadable> {
        if assistant.is_sidechain == Some(true) {
            return Ok(None);
        }
        // The error message is written by Claude Code, under the synthetic model name; it ends
        // the turn and is not an answer.
        if assistant.is_api_error_message == Some(true) {
            return Ok((!self.seen.contains(&assistant.uuid)
                && self.seen.insert(assistant.uuid.clone()))
            .then_some(Record::TurnEnd(RowEnd::Error)));
        }
        if assistant.is_synthetic() {
            return Ok(None);
        }
        let RawAssistant { uuid, message, .. } = assistant;
        if self.seen.contains(&uuid) {
            return Ok(None);
        }
        let mut row = Row::default();
        let mut blocks = Vec::new();
        for raw in message.content {
            let block = assistant_block(raw, &self.seen_tools, &self.seen_results, &mut row)?;
            if let Some(block) = block {
                blocks.push(block);
            }
        }
        if let Some(counts) = message.usage.map(Usage::from) {
            self.usages.insert(message.id.clone(), counts);
        }
        self.seen.insert(uuid.clone());
        self.seen_tools.extend(row.tools);
        self.seen_results.extend(row.results);
        if blocks.is_empty() {
            return Ok(None);
        }
        Ok(Some(Record::Assistant {
            uuid,
            message_id: message.id,
            blocks,
        }))
    }

    fn user_record(&mut self, user: RawUser) -> Result<Option<Record>, Unreadable> {
        let person = user.is_person();
        let harness = user.is_harness_marker();
        // A prompt Claude Code wrote itself, such as a background task notification.
        let own_prompt = user.origin_kind().is_some_and(|kind| kind != "human");
        let RawUser { uuid, message, .. } = user;
        if self.seen.contains(&uuid) {
            return Ok(None);
        }
        let record = match message.content {
            UserContent::Text(_) if harness => Some(Record::TurnEnd(RowEnd::Interrupt)),
            UserContent::Blocks(blocks) if harness && !has_tool_result(&blocks) => {
                Some(Record::TurnEnd(RowEnd::Interrupt))
            }
            UserContent::Text(text) if person => {
                let text = unwrap_pasted(&text);
                (!text.is_empty()).then_some(Record::User {
                    uuid: uuid.clone(),
                    text,
                })
            }
            UserContent::Text(_) if own_prompt => Some(Record::Prompt { uuid: uuid.clone() }),
            UserContent::Text(_) => None,
            UserContent::Blocks(blocks) => {
                let mut row = Row::default();
                let (texts, results) = user_blocks(blocks, person, &self.seen_results, &mut row)?;
                self.seen_results.extend(row.results);
                if !results.is_empty() {
                    Some(Record::ToolResults {
                        uuid: uuid.clone(),
                        results,
                        text: (!texts.is_empty()).then(|| texts.join("\n")),
                    })
                } else if !texts.is_empty() {
                    Some(Record::User {
                        uuid: uuid.clone(),
                        text: texts.join("\n"),
                    })
                } else if own_prompt {
                    Some(Record::Prompt { uuid: uuid.clone() })
                } else {
                    None
                }
            }
        };
        self.seen.insert(uuid);
        Ok(record)
    }
}

fn has_tool_result(blocks: &[super::jsonl::RawBlock]) -> bool {
    blocks
        .iter()
        .any(|block| block.kind == "tool_result" || block.kind.ends_with("_tool_result"))
}

impl From<RawUsage> for Usage {
    fn from(raw: RawUsage) -> Self {
        Self {
            input_tokens: raw.input_tokens.unwrap_or_default(),
            cache_creation_input_tokens: raw.cache_creation_input_tokens.unwrap_or_default(),
            cache_read_input_tokens: raw.cache_read_input_tokens.unwrap_or_default(),
            output_tokens: raw.output_tokens.unwrap_or_default(),
        }
    }
}
