use std::path::PathBuf;

use serde::Deserialize;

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
}
