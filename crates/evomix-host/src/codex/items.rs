//! The steps of a turn, such as commands and file changes.

use std::collections::HashSet;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;

use super::message::ResponseError;
use crate::Event;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Item {
    AgentMessage {
        id: String,
        text: String,
    },
    CommandExecution {
        id: String,
        command: String,
        status: String,
        aggregated_output: Option<String>,
    },
    FileChange {
        id: String,
        changes: Vec<Change>,
        status: String,
    },
    McpToolCall {
        id: String,
        server: String,
        tool: String,
        status: String,
        arguments: Value,
        result: Option<McpResult>,
        error: Option<ResponseError>,
    },
    WebSearch {
        id: String,
        query: String,
    },
    /// Messages of the person, reasoning, plans and the like are not reported.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
pub struct Change {
    path: PathBuf,
    kind: ChangeKind,
    diff: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ChangeKind {
    Add,
    Delete,
    Update { move_path: Option<PathBuf> },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpResult {
    content: Vec<Value>,
    #[serde(default)]
    structured_content: Value,
}

impl Item {
    pub fn started(self) -> Vec<Event> {
        let (id, tool, input) = match self {
            Self::CommandExecution { id, command, .. } => (id, "shell".to_owned(), command),
            Self::FileChange { id, changes, .. } => {
                (id, "apply_patch".to_owned(), describe(&changes))
            }
            Self::McpToolCall {
                id,
                server,
                tool,
                arguments,
                ..
            } => (id, format!("{server}.{tool}"), arguments.to_string()),
            Self::WebSearch { id, query } => (id, "web_search".to_owned(), query),
            Self::AgentMessage { .. } | Self::Other => return Vec::new(),
        };
        vec![Event::ToolStarted { id, tool, input }]
    }

    /// `streamed` holds the unfinished messages whose text is already reported.
    pub fn completed(self, streamed: &mut HashSet<String>) -> Vec<Event> {
        match self {
            Self::AgentMessage { id, text } if !streamed.remove(&id) && !text.is_empty() => {
                vec![Event::Text(text)]
            }
            Self::CommandExecution {
                id,
                status,
                aggregated_output,
                ..
            } => vec![finished(id, aggregated_output.unwrap_or_default(), &status)],
            Self::FileChange {
                id,
                changes,
                status,
            } => file_changes(id, changes, &status),
            Self::McpToolCall {
                id,
                status,
                result,
                error,
                ..
            } => {
                let output = error.map(|error| error.message);
                let output = output.or_else(|| result.map(McpResult::text));
                vec![finished(id, output.unwrap_or_default(), &status)]
            }
            Self::WebSearch { id, .. } => vec![finished(id, String::new(), "completed")],
            Self::AgentMessage { .. } | Self::Other => Vec::new(),
        }
    }
}

fn finished(id: String, output: String, status: &str) -> Event {
    let failed = status != "completed";
    Event::ToolFinished { id, output, failed }
}

/// The files count as changed only when the whole change was made.
fn file_changes(id: String, changes: Vec<Change>, status: &str) -> Vec<Event> {
    let mut events = vec![finished(id, String::new(), status)];
    if status == "completed" {
        for change in changes {
            let renamed = match change.kind {
                ChangeKind::Update { move_path } => move_path,
                ChangeKind::Add | ChangeKind::Delete => None,
            };
            let paths = [Some(change.path), renamed].into_iter().flatten();
            events.extend(paths.map(|path| Event::FileChanged { path }));
        }
    }
    events
}

fn describe(changes: &[Change]) -> String {
    let describe = |change: &Change| {
        let path = change.path.display();
        let (verb, target) = match &change.kind {
            ChangeKind::Add => ("add", String::new()),
            ChangeKind::Delete => ("delete", String::new()),
            ChangeKind::Update { move_path } => {
                let target = move_path.as_ref();
                let target = target.map(|target| format!(" -> {}", target.display()));
                ("update", target.unwrap_or_default())
            }
        };
        format!("{verb} {path}{target}\n{}", change.diff)
    };
    changes.iter().map(describe).collect::<Vec<_>>().join("\n")
}

impl McpResult {
    /// What is not text is named by its kind, so that it does not look like an empty answer.
    fn text(self) -> String {
        let parts = self.content.iter().map(|content| {
            let kind = content["type"].as_str().unwrap_or("content");
            let text = content["text"].as_str().map(ToOwned::to_owned);
            text.unwrap_or_else(|| format!("[{kind}]"))
        });
        let text = parts.collect::<Vec<_>>().join("\n");
        if text.is_empty() && !self.structured_content.is_null() {
            return self.structured_content.to_string();
        }
        text
    }
}
