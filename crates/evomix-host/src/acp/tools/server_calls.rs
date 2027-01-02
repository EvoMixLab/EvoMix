//! The calls of MCP servers that run now. A form of a server ends with them, because Claude Code goes on waiting for
//! its answer after the server has given up, and only says which server has asked.

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::oneshot;

use super::{ToolHandle, lock_states};

pub(super) struct ServerCall {
    server: String,
    tool_use_id: String,
    /// Empty for Claude itself.
    agent_id: String,
    prompt_id: String,
    /// What the server has asked since then. Dropping the last copy of a sender ends the form.
    forms: Vec<Arc<oneshot::Sender<()>>>,
}

impl ToolHandle {
    /// Takes every hook, also those of subagents.
    pub(crate) fn follow_server_calls(&self, event: &str, hook: &Value) {
        let text = |place: &str| {
            let found = hook.pointer(place).and_then(Value::as_str);
            found.unwrap_or_default().to_owned()
        };
        let (agent_id, prompt_id) = (text("/agent_id"), text("/prompt_id"));
        match event {
            "PreToolUse" => {
                let server = text("/mcp_server/name");
                if !server.is_empty() {
                    lock_states(&self.inner).server_calls.push(ServerCall {
                        server,
                        tool_use_id: text("/tool_use_id"),
                        agent_id,
                        prompt_id,
                        forms: Vec::new(),
                    });
                }
            }
            "PostToolUse" | "PostToolUseFailure" | "PermissionDenied" => {
                self.end_server_call(&text("/tool_use_id"));
            }
            "SubagentStop" => self.end_server_calls(|call| call.agent_id == agent_id),
            "Stop" | "StopFailure" | "Interrupt" => {
                let is_own = |call: &ServerCall| call.agent_id.is_empty();
                self.end_server_calls(|call| is_own(call) && call.prompt_id == prompt_id);
            }
            _ => {}
        }
    }

    /// Also for a call that was refused, of which no hook tells the end.
    pub(crate) fn end_server_call(&self, tool_use_id: &str) {
        self.end_server_calls(|call| call.tool_use_id == tool_use_id);
    }

    fn end_server_calls(&self, has_ended: impl Fn(&ServerCall) -> bool) {
        let calls = &mut lock_states(&self.inner).server_calls;
        calls.retain(|call| !has_ended(call));
    }

    /// The wait that ends with the last call of this server that runs now. `None` if there is none: the server then
    /// asks for a call that goes on in the background, and no hook says when that ends.
    pub(crate) fn watch_server_calls(&self, server: &str) -> Option<oneshot::Receiver<()>> {
        let (ended, receiver) = oneshot::channel();
        let ended = Arc::new(ended);
        let calls = &mut lock_states(&self.inner).server_calls;
        for call in calls.iter_mut().filter(|call| call.server == server) {
            call.forms.push(ended.clone());
        }
        (Arc::strong_count(&ended) > 1).then_some(receiver)
    }
}
