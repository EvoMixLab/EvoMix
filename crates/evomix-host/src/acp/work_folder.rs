//! The folder in which Claude Code works: that of the session, or a worktree.

use std::sync::{Mutex, PoisonError};

use serde_json::Value;

/// In a request for a permission. `evomix/cwd` is not enough, because it also follows every `cd`, but what a
/// person allows counts in the whole worktree.
pub(crate) const WORK_FOLDER_META_KEY: &str = "evomix/workFolder";

#[derive(Default)]
pub(crate) struct WorkFolder(Mutex<Option<String>>);

impl WorkFolder {
    /// Takes the hooks of the main conversation. The first one names the folder, because no `cd` comes before it.
    pub(crate) fn follow(&self, event: &str, hook: &Value) {
        let text = |key: &str| hook.get(key).and_then(Value::as_str);
        // Of a session that goes on in its worktree, this hook still names the folder of its start.
        if event == "SessionStart" {
            return;
        }
        let moves = event == "PostToolUse"
            && matches!(text("tool_name"), Some("EnterWorktree" | "ExitWorktree"));
        let mut folder = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if (moves || folder.is_none())
            && let Some(current) = text("cwd")
        {
            *folder = Some(current.to_owned());
        }
    }

    pub(crate) fn get(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
