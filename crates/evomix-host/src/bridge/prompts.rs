//! Messages to Claude Code, and what its answers to the prompts tell about the messages.

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::ops::RangeInclusive;

use agent_client_protocol::v1::schema::{
    ContentBlock, PromptRequest, PromptResponse, StopReason, TextContent,
};
use serde_json::Value;

use super::failures::{self, Failure};
use super::{ClaudeCode, message};
use crate::acp::prompt_rules::plain_or_address;
use crate::agent::blocked;
use crate::{AgentKind, Event, Part, Step};

pub struct Prompt {
    request: u64,
    messages: RangeInclusive<u64>,
    taken: bool,
}

/// The text that Claude Code takes for some messages: each path on a line of its own, then the text
/// below. A line that is the path of a picture makes Claude Code read the picture, and a path with a blank
/// before an `@` goes as its address.
pub(super) fn text_of(input: &[Part]) -> String {
    let mut text = String::new();
    let mut last: Option<&Part> = None;
    for part in input {
        let piece: Cow<'_, str> = match part {
            Part::Text(piece) => Cow::Borrowed(piece.as_str()),
            Part::Picture(path) | Part::File(path) => plain_or_address(path),
        };
        if let Some(previous) = last {
            let separator = if matches!(previous, Part::Text(_)) {
                "\n\n"
            } else {
                "\n"
            };
            text.push_str(separator);
        }
        text.push_str(&piece);
        last = Some(part);
    }
    text
}

impl ClaudeCode {
    /// Sends the text as a prompt of its own. Claude Code takes it into its conversation at some point.
    pub(super) fn prompt(
        &mut self,
        session: String,
        messages: RangeInclusive<u64>,
        text: &str,
    ) -> Step {
        self.last_id += 1;
        let request = self.last_id;
        let block = ContentBlock::Text(TextContent::new(text));
        match message::encode(&PromptRequest::new(session, vec![block])) {
            Ok(params) => {
                self.prompts.push_back(Prompt {
                    request,
                    messages,
                    taken: false,
                });
                let line = message::request(request, "session/prompt", &params);
                Step {
                    lines: vec![line],
                    ..Step::default()
                }
            }
            Err(reason) => self.start_again(reason),
        }
    }

    pub(super) fn take_prompt(&mut self, request: u64) -> Option<Prompt> {
        let index = self
            .prompts
            .iter()
            .position(|prompt| prompt.request == request)?;
        self.prompts.remove(index)
    }

    /// `_evomix/message_taken`: the oldest text that is not taken yet is now in the conversation.
    pub(super) fn message_taken(&mut self) -> Step {
        if let Some(prompt) = self.prompts.iter_mut().find(|prompt| !prompt.taken) {
            prompt.taken = true;
            let through = *prompt.messages.end();
            if self.dropped {
                return Step::default();
            }
            return Step {
                events: vec![Event::Taken { through }],
                ..Step::default()
            };
        }
        self.start_again(failures::TAKEN_UNSENT.to_owned())
    }

    pub(super) fn prompt_answered(
        &mut self,
        prompt: Prompt,
        outcome: Result<Value, Value>,
    ) -> Step {
        let mut step = match outcome {
            Ok(result) => self.turn_ended(&prompt, result),
            Err(error) => self.turn_failed(&prompt, &error),
        };
        if let Some(end) = self.end.take()
            && step.events.is_empty()
        {
            step.events.push(Event::Failed(end));
        }
        self.close(step)
    }

    /// The turn ends with a stop reason. A text that is not taken is dropped, except when the person
    /// cancelled the turn, which needs no words.
    fn turn_ended(&self, prompt: &Prompt, result: Value) -> Step {
        match serde_json::from_value::<PromptResponse>(result) {
            Err(error) => Step {
                events: vec![Event::Failed(failures::unreadable_turn(&error.to_string()))],
                start_again: !prompt.taken,
                ..Step::default()
            },
            Ok(_) if prompt.taken => Step::default(),
            Ok(response) => match response.stop_reason {
                StopReason::Cancelled => Step {
                    start_again: true,
                    ..Step::default()
                },
                _ => Step {
                    events: self.not_taken(),
                    start_again: true,
                    ..Step::default()
                },
            },
        }
    }

    /// A refused message is blocked, so that it does not come back with the messages after it.
    fn turn_failed(&self, prompt: &Prompt, error: &Value) -> Step {
        let failure = Failure::read(error);
        let (first, through) = (*prompt.messages.start(), *prompt.messages.end());
        match failure.kind.as_deref() {
            Some("blocked_by_hook") => Step {
                events: vec![blocked(
                    AgentKind::ClaudeCode,
                    &prompt.messages,
                    &failure.detail,
                )],
                ..Step::default()
            },
            None if failure.code == Some(-32602) => Step {
                events: vec![Event::Blocked {
                    first,
                    through,
                    reason: failures::refused(first != through, &failure),
                }],
                ..Step::default()
            },
            _ => {
                let (reason, restarts) = failures::turn(&failure);
                Step {
                    events: vec![Event::Failed(reason)],
                    start_again: restarts || !prompt.taken,
                    ..Step::default()
                }
            }
        }
    }

    /// After a dropped text, the session says nothing more about the texts behind it.
    fn not_taken(&self) -> Vec<Event> {
        if self.dropped {
            Vec::new()
        } else {
            vec![Event::Failed(failures::NOT_TAKEN.to_owned())]
        }
    }
}
