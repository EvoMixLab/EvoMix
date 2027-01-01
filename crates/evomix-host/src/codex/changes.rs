//! What Codex changes in files.

use std::collections::HashMap;
use std::path::PathBuf;

use evomix_protocol::{EditKind, FileEdit};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub struct Change {
    pub path: PathBuf,
    pub kind: ChangeKind,
    /// The text of a new or deleted file, or else a difference.
    diff: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ChangeKind {
    Add,
    Delete,
    Update { move_path: Option<PathBuf> },
}

impl Change {
    pub fn describe(&self) -> String {
        let path = self.path.display();
        let (verb, target) = match &self.kind {
            ChangeKind::Add => ("add", String::new()),
            ChangeKind::Delete => ("delete", String::new()),
            ChangeKind::Update { move_path } => {
                let target = move_path.as_ref();
                let target = target.map(|target| format!(" -> {}", target.display()));
                ("update", target.unwrap_or_default())
            }
        };
        format!("{verb} {path}{target}\n{}", self.diff)
    }

    /// The change as a person sees it. The host looks at the disk for the rest.
    fn edit(&self) -> FileEdit {
        let (kind, difference) = match &self.kind {
            ChangeKind::Add => (EditKind::Create, whole(&self.diff, '+')),
            ChangeKind::Delete => (EditKind::Delete, whole(&self.diff, '-')),
            ChangeKind::Update { move_path: None } => (EditKind::Change, self.diff.clone()),
            ChangeKind::Update {
                move_path: Some(target),
            } => {
                let to = target.display().to_string();
                // Codex adds this to the difference.
                let end = format!("\n\nMoved to: {to}");
                let difference = self.diff.strip_suffix(&end).unwrap_or(&self.diff);
                (EditKind::Move { to }, difference.to_owned())
            }
        };
        FileEdit {
            path: self.path.display().to_string(),
            leads_to: None,
            is_outside: false,
            kind,
            difference,
            not_compared: None,
        }
    }
}

/// The difference between nothing and this text, or the other way round.
fn whole(text: &str, sign: char) -> String {
    if text.is_empty() {
        return String::new();
    }
    let lines = match text.split_inclusive('\n').count() {
        1 => "1".to_owned(),
        count => format!("1,{count}"),
    };
    let mut difference = match sign {
        '+' => format!("@@ -0,0 +{lines} @@\n"),
        _ => format!("@@ -{lines} +0,0 @@\n"),
    };
    for line in text.split_inclusive('\n') {
        difference.push(sign);
        difference.push_str(line);
    }
    if !text.ends_with('\n') {
        difference.push_str("\n\\ No newline at end of file\n");
    }
    difference
}

/// The changes that Codex has begun, also those of its subagents. When it asks for one, it only
/// names the call.
#[derive(Default)]
pub struct Changes(HashMap<Call, Begun>);

/// The thread and the item.
type Call = (String, String);

struct Begun {
    turn: String,
    changes: Vec<Change>,
}

impl Changes {
    /// Reads `item/started`.
    pub fn begin(&mut self, params: &Value) {
        // One that cannot be read is missing later, and then the request is refused.
        let changes = serde_json::from_value(params["item"]["changes"].clone());
        if let (Some(call), Some(turn), Ok(changes)) =
            (call(params), params["turnId"].as_str(), changes)
        {
            let turn = turn.to_owned();
            self.0.insert(call, Begun { turn, changes });
        }
    }

    /// Reads `item/completed`.
    pub fn end(&mut self, params: &Value) {
        if let Some(call) = call(params) {
            self.0.remove(&call);
        }
    }

    /// Codex does not say of every change that it is done.
    pub fn end_turn(&mut self, turn: &str) {
        self.0.retain(|_, begun| begun.turn != turn);
    }

    /// Empty if Codex has not reported this call.
    pub fn of(&self, thread: &str, item: &str) -> Vec<FileEdit> {
        let call = (thread.to_owned(), item.to_owned());
        let begun = self.0.get(&call);
        begun.map_or_else(Vec::new, |begun| {
            begun.changes.iter().map(Change::edit).collect()
        })
    }
}

fn call(params: &Value) -> Option<Call> {
    let thread = params["threadId"].as_str()?;
    let item = params["item"]["id"].as_str()?;
    Some((thread.to_owned(), item.to_owned()))
}
