//! Turns what Claude Code writes into events.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::lines::{
    Assistant, Block, Content, Delta, Init, Line, Piece, Response, StreamEvent, System, Tokens,
    ToolOutput, TurnResult, User,
};
use super::unreadable::{complaint, parse};
use super::{ClaudeCode, INITIALIZE, say};
use crate::{Event, Step};

const ENDED_BY_HOOK: &str =
    "A Claude Code hook ended this turn early, and Claude Code does not say which one or why";

const BROKE_OFF: &str =
    "The answer broke off. If Claude Code tries again, the text above can come twice";

/// What is remembered from one line to the next.
#[derive(Default)]
pub struct Reading {
    /// The message that arrives piece by piece.
    streamed: Option<String>,
    /// The last block of that message that had text.
    text_block: Option<u64>,
    /// The file that each unfinished tool call is about to change.
    changing: HashMap<String, PathBuf>,
    /// Set from the start of a turn to its result.
    working: bool,
    /// Set once this turn has reported an error, which its result repeats.
    failed: bool,
    /// Set once the model and the permission mode have been compared with those asked for.
    compared: bool,
}

impl ClaudeCode {
    pub(super) fn read(&mut self, line: &str) -> Step {
        if line.trim().is_empty() {
            return Step::default();
        }
        let line = match parse(line) {
            Ok(line) => line,
            Err((line, error)) => return self.unreadable(&line, &error),
        };
        let events = match line {
            Line::ControlRequest {
                request_id,
                request,
            } => return refuse(&request_id, &request.subtype),
            Line::ControlResponse { response } => self.initialized(response),
            Line::System(System::Init(init)) => self.turn_started(init),
            Line::StreamEvent(piece) => self.piece(piece),
            Line::Assistant(assistant) => self.whole(assistant),
            Line::User(user) => self.tool_results(user),
            Line::Result(result) => self.turn_ended(result),
            Line::System(System::ModelFallback { content }) => vec![Event::Failed(content)],
            Line::System(System::Informational { content, level }) if level == "warning" => {
                vec![Event::Failed(content)]
            }
            Line::System(_) | Line::Other => Vec::new(),
        };
        Step {
            events,
            ..Step::default()
        }
    }

    fn initialized(&self, response: Response) -> Vec<Event> {
        if response.request_id != INITIALIZE {
            return Vec::new();
        }
        let event = if response.subtype == "success" {
            let session = self.session.clone();
            Event::Ready { session }
        } else {
            let reason = response.error.unwrap_or(response.subtype);
            Event::Failed(format!("Claude Code did not start: {reason}"))
        };
        vec![event]
    }

    fn turn_started(&mut self, init: Init) -> Vec<Event> {
        let mut events = Vec::new();
        if !std::mem::replace(&mut self.reading.compared, true) {
            events.extend(self.other_mode(&init.permission_mode));
            events.extend(self.other_model(&init.model));
        }
        self.reading.working = true;
        // `/clear` starts a new session, which is then the one to resume.
        let session = init.session_id;
        if session != self.session {
            self.session.clone_from(&session);
            events.push(Event::Ready { session });
        }
        events
    }

    fn piece(&mut self, line: Piece) -> Vec<Event> {
        if line.parent_tool_use_id.is_some() {
            return Vec::new();
        }
        if let Some(dropped) = line.abandoned_blocks {
            let last = self.reading.text_block;
            let lost_text = last.is_some_and(|block| block >= dropped.from_block_index);
            let failure = lost_text.then(|| Event::Failed(BROKE_OFF.to_owned()));
            return failure.into_iter().collect();
        }
        match line.event {
            StreamEvent::MessageStart { message } => {
                self.reading.streamed = Some(message.id);
                self.reading.text_block = None;
                Vec::new()
            }
            StreamEvent::ContentBlockDelta {
                index,
                delta: Delta::TextDelta { text },
            } => {
                self.reading.text_block = Some(index);
                vec![Event::Text(text)]
            }
            _ => Vec::new(),
        }
    }

    fn whole(&mut self, line: Assistant) -> Vec<Event> {
        // A subagent's text is not an answer to the person, and streamed text has arrived already.
        let new_text = line.parent_tool_use_id.is_none()
            && self.reading.streamed.as_ref() != Some(&line.message.id);
        let failed = line.error.is_some() || line.is_api_error_message;
        let events = line
            .message
            .content
            .into_iter()
            .filter_map(|block| match block {
                Block::Text { text } if new_text && failed => {
                    self.reading.failed = true;
                    Some(Event::Failed(text))
                }
                Block::Text { text } if new_text => Some(Event::Text(text)),
                Block::ToolUse { id, name, input } => Some(self.tool_started(id, name, &input)),
                _ => None,
            });
        events.collect()
    }

    fn tool_started(&mut self, id: String, tool: String, input: &Value) -> Event {
        let parameter = match tool.as_str() {
            "Write" | "Edit" => Some("file_path"),
            "NotebookEdit" => Some("notebook_path"),
            _ => None,
        };
        if let Some(path) = parameter.and_then(|parameter| input[parameter].as_str()) {
            self.reading.changing.insert(id.clone(), path.into());
        }
        let input = input.to_string();
        Event::ToolStarted { id, tool, input }
    }

    fn tool_results(&mut self, line: User) -> Vec<Event> {
        let Content::Blocks(blocks) = line.message.content else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for block in blocks {
            let Block::ToolResult {
                tool_use_id,
                content,
                is_error,
            } = block
            else {
                continue;
            };
            let changed = self.reading.changing.remove(&tool_use_id);
            events.push(Event::ToolFinished {
                id: tool_use_id,
                output: text_of(content),
                failed: is_error,
            });
            if let Some(asked) = changed.filter(|_| !is_error) {
                let path = changed_file(&line.tool_use_result).unwrap_or(asked);
                events.push(Event::FileChanged { path });
            }
        }
        events
    }

    fn turn_ended(&mut self, result: TurnResult) -> Vec<Event> {
        let mut events = Vec::new();
        events.extend(self.failure(&result).map(Event::Failed));
        events.extend(result.model_usage_since_last_result.and_then(usage));
        events.extend(self.waiting());
        events
    }

    /// What went wrong in the turn, unless it has been reported.
    fn failure(&self, result: &TurnResult) -> Option<String> {
        if !result.is_error {
            let reason = result.terminal_reason.as_deref();
            let by_hook = matches!(reason, Some("hook_stopped" | "tool_deferred"));
            return by_hook.then(|| ENDED_BY_HOOK.to_owned());
        }
        match (&result.errors, &result.result) {
            (Some(errors), _) if !errors.is_empty() => Some(errors.join("\n")),
            _ if self.reading.failed => None,
            (_, Some(text)) if !text.is_empty() => Some(text.clone()),
            _ => Some(result.subtype.clone()),
        }
    }

    /// There is nothing to wait for outside a turn, as when a session cannot be resumed.
    fn waiting(&mut self) -> Option<Event> {
        self.reading.failed = false;
        std::mem::take(&mut self.reading.working).then_some(Event::Waiting)
    }

    /// A turn still ends with `Waiting` when its first or last line is JSON that cannot be read; a
    /// cut line is the last that the agent wrote, so the last event of the session follows it.
    fn unreadable(&mut self, line: &str, error: &serde_json::Error) -> Step {
        let mut events = vec![Event::Failed(complaint(line, error))];
        let value: Value = serde_json::from_str(line).unwrap_or_default();
        match (value["type"].as_str(), value["subtype"].as_str()) {
            (Some("system"), Some("init")) => self.reading.working = true,
            (Some("result"), _) => events.extend(self.waiting()),
            _ => {}
        }
        Step {
            events,
            ..Step::default()
        }
    }
}

/// A hook can send a tool to another file than the one that the model asked for.
fn changed_file(result: &Value) -> Option<PathBuf> {
    let path = result["filePath"]
        .as_str()
        .or_else(|| result["notebook_path"].as_str());
    path.map(PathBuf::from)
}

fn text_of(output: Option<ToolOutput>) -> String {
    match output {
        None => String::new(),
        Some(ToolOutput::Text(text)) => text,
        Some(ToolOutput::Parts(parts)) => {
            let texts = parts.into_iter().map(|part| {
                part.text
                    .unwrap_or_else(|| format!("[{kind}]", kind = part.kind))
            });
            texts.collect::<Vec<_>>().join("\n")
        }
    }
}

/// What all models used together, unless it was nothing.
fn usage(models: HashMap<String, Tokens>) -> Option<Event> {
    let mut input_tokens = 0;
    let mut output_tokens = 0;
    for tokens in models.values() {
        input_tokens += tokens.input_tokens
            + tokens.cache_creation_input_tokens
            + tokens.cache_read_input_tokens;
        output_tokens += tokens.output_tokens;
    }
    (input_tokens + output_tokens > 0).then_some(Event::Usage {
        input_tokens,
        output_tokens,
    })
}

/// Claude Code waits for an answer to every request, so it gets one that says no.
fn refuse(request_id: &str, subtype: &str) -> Step {
    let reason = format!("Claude Code asked for {subtype}, which EvoMix cannot answer yet");
    let mut step = say(&json!({
        "type": "control_response",
        "response": {"subtype": "error", "request_id": request_id, "error": reason},
    }));
    step.events.push(Event::Failed(reason));
    step
}
