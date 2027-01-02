//! The calls of MCP servers that run now. A form of a server ends with them, because Claude Code goes on waiting for
//! its answer after the server has given up, and only says which server has asked.

use std::sync::Arc;

use evomix_protocol::Why;
use serde_json::Value;
use tokio::sync::oneshot;

use super::{ToolHandle, lock_states};

/// The kind of a task in the background that is a call of a server.
const SERVER_CALL: &str = "MCP task";
/// Kinds of tasks in which no agent works.
const WITHOUT_AGENT: [&str; 3] = [SERVER_CALL, "shell", "monitor"];

pub(super) struct ServerCall {
    server: String,
    waits: Waits,
    /// What the server has asked since then. Dropping the last copy of a sender ends the form.
    forms: Vec<Arc<oneshot::Sender<Why>>>,
}

/// Who waits for the result of the call.
#[derive(PartialEq)]
enum Waits {
    /// Claude itself has no `agent_id`.
    Agent {
        agent_id: String,
        tool_use_id: String,
    },
    /// Nobody, because the call goes on in the background. Claude Code then only names its server.
    Nobody,
}

impl ServerCall {
    fn new(server: &str, waits: Waits) -> Self {
        Self {
            server: server.to_owned(),
            waits,
            forms: Vec::new(),
        }
    }

    fn is(&self, call: &str) -> bool {
        matches!(&self.waits, Waits::Agent { tool_use_id, .. } if tool_use_id == call)
    }

    fn is_of(&self, agent: &str) -> bool {
        matches!(&self.waits, Waits::Agent { agent_id, .. } if agent_id == agent)
    }
}

impl ToolHandle {
    /// Takes every hook, also those of subagents.
    pub(crate) fn follow_server_calls(&self, event: &str, hook: &Value) {
        let text = |place: &str| {
            let found = hook.pointer(place).and_then(Value::as_str);
            found.unwrap_or_default()
        };
        let (agent_id, tool_use_id) = (text("/agent_id"), text("/tool_use_id"));
        let server = text("/mcp_server/name");
        let calls = &mut lock_states(&self.inner).server_calls;
        match event {
            "PreToolUse" if !server.is_empty() => {
                let waits = Waits::Agent {
                    agent_id: agent_id.to_owned(),
                    tool_use_id: tool_use_id.to_owned(),
                };
                calls.push(ServerCall::new(server, waits));
            }
            "PostToolUse" if goes_on(hook) => {
                for call in calls.iter_mut().filter(|call| call.is(tool_use_id)) {
                    call.waits = Waits::Nobody;
                }
            }
            "PostToolUse" | "PostToolUseFailure" | "PermissionDenied" => {
                calls.retain(|call| !call.is(tool_use_id));
            }
            "Stop" | "StopFailure" | "Interrupt" | "SubagentStop" => {
                calls.retain(|call| !call.is_of(agent_id));
            }
            _ => {}
        }
        let Some(tasks) = hook["background_tasks"].as_array() else {
            return;
        };
        if event == "Stop" && agent_id.is_empty() {
            end_without_agents(calls, tasks);
        }
        keep_in_background(calls, tasks);
    }

    /// For a call that was refused, of which no hook tells the end.
    pub(crate) fn end_server_call(&self, tool_use_id: &str) {
        let calls = &mut lock_states(&self.inner).server_calls;
        calls.retain(|call| !call.is(tool_use_id));
    }

    /// The wait that ends with the last call of this server that runs now. `None` if EvoMix knows of none.
    pub(crate) fn watch_server_calls(&self, server: &str) -> Option<oneshot::Receiver<Why>> {
        let (ended, receiver) = oneshot::channel();
        let ended = Arc::new(ended);
        let calls = &mut lock_states(&self.inner).server_calls;
        for call in calls.iter_mut().filter(|call| call.server == server) {
            call.forms.push(ended.clone());
        }
        (Arc::strong_count(&ended) > 1).then_some(receiver)
    }
}

/// Whether Claude has only read that the call goes on in the background. If some other result has this word too, the
/// call counts as running until the end of the turn.
fn goes_on(hook: &Value) -> bool {
    hook["tool_response"].to_string().contains("background")
}

/// No hook says that a subagent was stopped. But at the end of Claude's own turn, every agent that still works has a
/// task. One task can have several agents, such as that of a workflow.
fn end_without_agents(calls: &mut Vec<ServerCall>, tasks: &[Value]) {
    let has_agent = |task: &Value| !WITHOUT_AGENT.iter().any(|kind| task["type"] == *kind);
    if !tasks.iter().any(has_agent) {
        calls.retain(|call| call.waits == Waits::Nobody);
    }
}

/// Takes over what Claude Code says at the end of a turn about the calls that go on.
fn keep_in_background(calls: &mut Vec<ServerCall>, tasks: &[Value]) {
    let calls_of_servers = tasks.iter().filter(|task| task["type"] == SERVER_CALL);
    let servers: Vec<_> = calls_of_servers
        .filter_map(|task| task["server"].as_str())
        .collect();
    calls.retain(|call| call.waits != Waits::Nobody || servers.contains(&call.server.as_str()));
    for server in servers {
        let is_known = |call: &ServerCall| call.waits == Waits::Nobody && call.server == server;
        if !calls.iter().any(is_known) {
            calls.push(ServerCall::new(server, Waits::Nobody));
        }
    }
}
