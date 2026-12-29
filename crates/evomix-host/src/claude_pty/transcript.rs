//! The transcript that Claude Code writes for a session: one JSON object per line.

use std::collections::HashSet;

use serde_json::Value;

use super::jsonl::{Raw, RawBlock, RawUsage, ToolResultContent, UserContent};

/// Reads the lines of a transcript and keeps every line that matters once.
#[derive(Default)]
pub struct Transcript {
    /// The identifiers of the lines that were taken already.
    seen: HashSet<String>,
}

/// One line of the transcript that matters: one that the person or the assistant wrote.
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    /// What the person wrote.
    User { uuid: String, text: String },
    /// What the assistant wrote, thought, or called in one message.
    Assistant {
        uuid: String,
        /// The identifier of the message, which the lines of one message share.
        message_id: String,
        blocks: Vec<Block>,
        usage: Option<Usage>,
    },
    /// What the tools returned.
    ToolResults {
        uuid: String,
        results: Vec<ToolResult>,
    },
}

/// One block of an assistant message.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(String),
    Thinking(String),
    ToolUse(ToolUse),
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

/// What one assistant message used, as Claude Code writes it.
///
/// Every line of a message carries the usage of the whole message so far, and the lines of a
/// message may differ: the last line of a `message_id` has the final numbers, so the usage of a
/// message is counted from its last line only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub output_tokens: u64,
}

impl Transcript {
    /// What one line of the transcript holds, unless the line is not new or does not matter.
    ///
    /// Lines of a side agent are left out: only the conversation of the main thread is shown. So
    /// are lines that Claude Code wrote itself, such as the `[Request interrupted by user]` mark of
    /// a cancelled turn, and the error messages that an API failure puts in the conversation.
    pub fn take(&mut self, line: &[u8]) -> Option<Record> {
        match serde_json::from_slice(line).ok()? {
            Raw::User(user) => {
                if user.is_sidechain == Some(true) || !user.is_person() {
                    return None;
                }
                if !self.seen.insert(user.uuid.clone()) {
                    return None;
                }
                user_record(user.uuid, user.message.content)
            }
            Raw::Assistant(assistant) => {
                if assistant.is_sidechain == Some(true)
                    || assistant.is_api_error_message == Some(true)
                {
                    return None;
                }
                if !self.seen.insert(assistant.uuid.clone()) {
                    return None;
                }
                let blocks: Vec<Block> = assistant
                    .message
                    .content
                    .into_iter()
                    .filter_map(block)
                    .collect();
                if blocks.is_empty() {
                    return None;
                }
                Some(Record::Assistant {
                    uuid: assistant.uuid,
                    message_id: assistant.message.id,
                    blocks,
                    usage: assistant.message.usage.map(Usage::from),
                })
            }
            Raw::Other => None,
        }
    }
}

fn user_record(uuid: String, content: UserContent) -> Option<Record> {
    let UserContent::Blocks(blocks) = content else {
        let UserContent::Text(text) = content else {
            return None;
        };
        return Some(Record::User { uuid, text });
    };
    let mut texts = Vec::new();
    let mut results = Vec::new();
    for block in blocks {
        match block {
            RawBlock::Text { text } => texts.push(text),
            RawBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => results.push(ToolResult {
                tool_use_id,
                is_error,
                text: result_text(content),
            }),
            _ => {}
        }
    }
    if !results.is_empty() {
        Some(Record::ToolResults { uuid, results })
    } else if !texts.is_empty() {
        Some(Record::User {
            uuid,
            text: texts.join("\n"),
        })
    } else {
        None
    }
}

fn block(raw: RawBlock) -> Option<Block> {
    match raw {
        RawBlock::Text { text } => Some(Block::Text(text)),
        // Most thinking blocks of a real transcript are empty.
        RawBlock::Thinking { thinking } if !thinking.is_empty() => Some(Block::Thinking(thinking)),
        RawBlock::ToolUse { id, name, input } => Some(Block::ToolUse(ToolUse { id, name, input })),
        _ => None,
    }
}

fn result_text(content: Option<ToolResultContent>) -> String {
    match content {
        None => String::new(),
        Some(ToolResultContent::Text(text)) => text,
        Some(ToolResultContent::Parts(parts)) => parts
            .into_iter()
            .map(|part| part.text.unwrap_or_else(|| format!("[{}]", part.kind)))
            .collect::<Vec<_>>()
            .join("\n"),
    }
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
