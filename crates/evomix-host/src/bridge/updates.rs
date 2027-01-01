//! What Claude Code writes in `session/update`: the text of its answer, its tools, and the files that
//! it changes. The other kinds of update are left out.

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, ToolCall, ToolCallContent, ToolCallStatus, ToolCallUpdate,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::ClaudeCode;
use super::failures;
use crate::{Event, Step};

impl ClaudeCode {
    pub(super) fn update(&mut self, params: &Value) -> Step {
        let update = &params["update"];
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => self.message_chunk(update),
            Some("tool_call") => self.tool_call(update),
            Some("tool_call_update") => self.tool_call_update(update),
            _ => Step::default(),
        }
    }

    fn message_chunk(&mut self, update: &Value) -> Step {
        let chunk: ContentChunk = match read(update) {
            Ok(chunk) => chunk,
            Err(step) => return step,
        };
        let withdrawn = chunk
            .meta
            .as_ref()
            .is_some_and(|meta| meta.get("evomix/withdrawn") == Some(&Value::Bool(true)));
        let ContentBlock::Text(text) = chunk.content else {
            return Step::default();
        };
        if withdrawn || text.text.is_empty() {
            return Step::default();
        }
        let Some(message) = chunk.message_id else {
            let reason = failures::NO_MESSAGE_ID.to_owned();
            return Step {
                events: vec![Event::Failed(reason)],
                ..Step::default()
            };
        };
        let piece = self.answer.piece(message.0.to_string(), text.text);
        Step {
            events: vec![piece],
            ..Step::default()
        }
    }

    fn tool_call(&mut self, update: &Value) -> Step {
        let call: ToolCall = match read(update) {
            Ok(call) => call,
            Err(step) => return step,
        };
        let id = call.tool_call_id.0.to_string();
        let file = changed_file(call.name.as_deref(), call.raw_input.as_ref());
        let input = call.raw_input.map(|input| input.to_string());
        let tool = call
            .name
            .filter(|name| !name.is_empty())
            .unwrap_or(call.title);
        let mut events = vec![Event::ToolStarted {
            id: id.clone(),
            tool,
            input: input.unwrap_or_default(),
        }];
        match call.status {
            // The call may carry its end already; no update with a terminal status follows it then.
            ToolCallStatus::Completed | ToolCallStatus::Failed => {
                let failed = call.status == ToolCallStatus::Failed;
                events.extend(ended(
                    id,
                    file,
                    failed,
                    &call.content,
                    call.raw_output.as_ref(),
                ));
            }
            _ => {
                self.calls.insert(id, file);
            }
        }
        Step {
            events,
            ..Step::default()
        }
    }

    /// Only the first end of a call that is still open counts. Other updates of it are left out.
    fn tool_call_update(&mut self, update: &Value) -> Step {
        let call: ToolCallUpdate = match read(update) {
            Ok(call) => call,
            Err(step) => return step,
        };
        let id = call.tool_call_id.0.to_string();
        let failed = match call.fields.status {
            Some(ToolCallStatus::Completed) => false,
            Some(ToolCallStatus::Failed) => true,
            _ => return Step::default(),
        };
        let Some(file) = self.calls.remove(&id) else {
            return Step::default();
        };
        let content = call.fields.content.unwrap_or_default();
        Step {
            events: ended(id, file, failed, &content, call.fields.raw_output.as_ref()),
            ..Step::default()
        }
    }
}

/// The events that end a call: its output, and the file it changed when it completed.
fn ended(
    id: String,
    file: Option<PathBuf>,
    failed: bool,
    content: &[ToolCallContent],
    raw: Option<&Value>,
) -> Vec<Event> {
    let output = output_text(content, raw);
    let mut events = vec![Event::ToolFinished { id, output, failed }];
    if let Some(path) = file.filter(|_| !failed) {
        events.push(Event::FileChanged { path });
    }
    events
}

/// Reads an update, or else a failure that says what cannot be read.
fn read<Update: DeserializeOwned>(update: &Value) -> Result<Update, Step> {
    serde_json::from_value(update.clone()).map_err(|error| Step {
        events: vec![Event::Failed(failures::unreadable_update(
            &error.to_string(),
        ))],
        ..Step::default()
    })
}

/// The text of the content of a call. Without text, it is the raw output: a string as it is,
/// nothing as an empty text, and anything else as JSON.
fn output_text(content: &[ToolCallContent], raw: Option<&Value>) -> String {
    let texts: Vec<&str> = content.iter().filter_map(text_of).collect();
    if !texts.is_empty() {
        return texts.join("\n");
    }
    match raw {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn text_of(item: &ToolCallContent) -> Option<&str> {
    match item {
        ToolCallContent::Content(content) => match &content.content {
            ContentBlock::Text(text) => Some(text.text.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// The file that Write, Edit and NotebookEdit change, as their input names it.
fn changed_file(name: Option<&str>, input: Option<&Value>) -> Option<PathBuf> {
    let key = match name? {
        "Write" | "Edit" => "file_path",
        "NotebookEdit" => "notebook_path",
        _ => return None,
    };
    input?[key].as_str().map(PathBuf::from)
}
