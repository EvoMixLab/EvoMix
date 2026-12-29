//! The transcript that Claude Code writes for a session: one JSON object per line.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::jsonl::{
    Raw, RawAssistant, RawBlock, RawUsage, RawUser, ToolResultContent, UserContent,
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
    /// What the tools returned, and the text that the person wrote in the same line, if any.
    ToolResults {
        uuid: String,
        results: Vec<ToolResult>,
        text: Option<String>,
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
/// message may differ: the last line of a `message_id` has the final numbers. `Transcript::usage_of`
/// keeps that last usage for each message.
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
    /// A line that cannot be read is an error and not skipped: the person has to hear that
    /// something is missing. Lines of a side agent and lines Claude Code wrote itself, such as
    /// the `[Request interrupted by user]` mark of a cancelled turn, are left out.
    pub fn take(&mut self, line: &[u8]) -> Result<Option<Record>, Unreadable> {
        if line.is_empty() {
            return Ok(None);
        }
        match parse(line)? {
            Raw::User(user) => {
                if user.is_sidechain == Some(true) {
                    return Ok(None);
                }
                if !self.seen.insert(user.uuid.clone()) {
                    return Ok(None);
                }
                Ok(self.user_record(user))
            }
            Raw::Assistant(assistant) => Ok(self.assistant_record(assistant)),
            Raw::Other => Ok(None),
        }
    }

    /// The usage of a message as of its last line so far. Every line of a message repeats the
    /// usage of the whole message so far, so summing the lines of a message counts it twice.
    pub fn usage_of(&self, message_id: &str) -> Option<Usage> {
        self.usages.get(message_id).copied()
    }

    fn assistant_record(&mut self, assistant: RawAssistant) -> Option<Record> {
        if assistant.is_sidechain == Some(true)
            || assistant.is_api_error_message == Some(true)
            || assistant.is_synthetic()
        {
            return None;
        }
        if !self.seen.insert(assistant.uuid.clone()) {
            return None;
        }
        let message = assistant.message;
        let blocks: Vec<Block> = message
            .content
            .into_iter()
            .filter_map(|raw| self.block(raw))
            .collect();
        let usage = message.usage.map(Usage::from);
        if let Some(counts) = usage {
            self.usages.insert(message.id.clone(), counts);
        }
        // A line that holds nothing else still carries the usage of its message.
        if blocks.is_empty() && usage.is_none() {
            return None;
        }
        Some(Record::Assistant {
            uuid: assistant.uuid,
            message_id: message.id,
            blocks,
            usage,
        })
    }

    fn user_record(&mut self, user: RawUser) -> Option<Record> {
        let person = user.is_person();
        let RawUser { uuid, message, .. } = user;
        let blocks = match message.content {
            UserContent::Text(text) if person => {
                return Some(Record::User {
                    uuid,
                    text: unwrap_pasted(&text),
                });
            }
            UserContent::Text(_) => return None,
            UserContent::Blocks(blocks) => blocks,
        };
        let (texts, results) = self.user_blocks(blocks, person);
        if !results.is_empty() {
            Some(Record::ToolResults {
                uuid,
                results,
                text: (!texts.is_empty()).then(|| texts.join("\n")),
            })
        } else if !texts.is_empty() {
            Some(Record::User {
                uuid,
                text: texts.join("\n"),
            })
        } else {
            None
        }
    }

    fn user_blocks(
        &mut self,
        blocks: Vec<RawBlock>,
        person: bool,
    ) -> (Vec<String>, Vec<ToolResult>) {
        let mut texts = Vec::new();
        let mut results = Vec::new();
        for block in blocks {
            match block {
                RawBlock::Text { text } if person && !text.is_empty() => {
                    texts.push(unwrap_pasted(&text));
                }
                RawBlock::Image if person => texts.push("[image]".to_owned()),
                RawBlock::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                } => {
                    // A result written again under another line is shown once.
                    if self.seen_results.insert(tool_use_id.clone()) {
                        results.push(ToolResult {
                            tool_use_id,
                            is_error: is_error.unwrap_or(false),
                            text: result_text(content),
                        });
                    }
                }
                _ => {}
            }
        }
        (texts, results)
    }

    fn block(&mut self, raw: RawBlock) -> Option<Block> {
        match raw {
            RawBlock::Text { text } if !text.is_empty() => Some(Block::Text(text)),
            // Most thinking blocks of a real transcript are empty.
            RawBlock::Thinking { thinking } if !thinking.is_empty() => {
                Some(Block::Thinking(thinking))
            }
            RawBlock::ToolUse { id, name, input } => {
                // A call written again under another line is shown once.
                self.seen_tools
                    .insert(id.clone())
                    .then_some(Block::ToolUse(ToolUse { id, name, input }))
            }
            _ => None,
        }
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
