use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::acp::hook_types::{
    HookEvent, HookEventSender, InterruptHook, MessageDisplayHook, PostToolUseFailureHook,
    PostToolUseHook, PreToolUseHook, SessionStartHook, StopFailureHook, StopHook,
    SubagentStartHook, SubagentStopHook, UserPromptSubmitHook,
};
use crate::acp::tools::{ToolHandle, tool_response_text};

pub(crate) enum ToolAction {
    Pre(PreToolUseHook),
    Done(PostToolUseHook),
    Failed(PostToolUseFailureHook),
    /// Answered once every action queued before it has been applied.
    Barrier(oneshot::Sender<()>),
}

/// Pending tool lifecycle actions; a full queue refuses the action (HTTP 503) instead of growing.
pub(crate) const TOOL_ACTION_CAPACITY: usize = 1024;

pub(crate) fn spawn_tool_worker(tools: ToolHandle) -> (mpsc::Sender<ToolAction>, JoinHandle<()>) {
    let (sender, receiver) = mpsc::channel(TOOL_ACTION_CAPACITY);
    let handle = tokio::spawn(run_tool_worker(tools, receiver));
    (sender, handle)
}

async fn run_tool_worker(tools: ToolHandle, mut receiver: mpsc::Receiver<ToolAction>) {
    while let Some(action) = receiver.recv().await {
        match action {
            ToolAction::Pre(pre) => {
                tools
                    .record_pre_tool(
                        &pre.session_id,
                        &pre.tool_use_id,
                        &pre.tool_name,
                        &pre.tool_input,
                    )
                    .await;
            }
            ToolAction::Done(done) => {
                tools
                    .complete_tool(
                        &done.tool_use_id,
                        false,
                        &tool_response_text(&done.tool_response),
                        Some(done.tool_response),
                    )
                    .await;
            }
            ToolAction::Failed(failed) => {
                let raw = json!({"error": failed.error, "is_interrupt": failed.is_interrupt});
                tools
                    .complete_tool(&failed.tool_use_id, true, &failed.error, Some(raw))
                    .await;
            }
            ToolAction::Barrier(applied) => {
                // The waiter may have given up; nothing else depends on this acknowledgement.
                let _ = applied.send(());
            }
        }
    }
}

/// Parses a non-permission hook payload that was already checked to be a JSON object.
pub(crate) fn parse_non_permission_event(event: &str, body: &[u8]) -> Option<HookEvent> {
    macro_rules! parse {
        ($ty:ty, $variant:ident) => {
            serde_json::from_slice::<$ty>(body)
                .ok()
                .map(HookEvent::$variant)
        };
    }
    match event {
        "SessionStart" => parse!(SessionStartHook, SessionStart),
        "UserPromptSubmit" => parse!(UserPromptSubmitHook, UserPromptSubmit),
        // Without its id a PreToolUse cannot be paired with its tool, so it is refused instead.
        "PreToolUse" => serde_json::from_slice::<PreToolUseHook>(body)
            .ok()
            .filter(|pre| !pre.tool_use_id.is_empty())
            .map(HookEvent::PreToolUse),
        "PostToolUse" => parse!(PostToolUseHook, PostToolUse),
        "PostToolUseFailure" => parse!(PostToolUseFailureHook, PostToolUseFailure),
        "MessageDisplay" => parse!(MessageDisplayHook, MessageDisplay),
        "Stop" => parse!(StopHook, Stop),
        "StopFailure" => parse!(StopFailureHook, StopFailure),
        "Interrupt" => parse!(InterruptHook, Interrupt),
        "SubagentStart" => parse!(SubagentStartHook, SubagentStart),
        "SubagentStop" => parse!(SubagentStopHook, SubagentStop),
        _ => None,
    }
}

/// Hooks fired inside a subagent carry its `agent_id`; only the subagent lifecycle events are session content.
pub(crate) fn is_subagent_content(event: &str, body: &Value) -> bool {
    !matches!(event, "SubagentStart" | "SubagentStop")
        && body.get("agent_id").is_some_and(|id| !id.is_null())
}

/// Enqueues one non-permission event without blocking. The tool slot is reserved before the event is
/// delivered, so `false` (HTTP 503, with a session fault recorded) leaves neither an event nor a tool
/// behind; an event that does not fit the stream waits in the ordered overflow instead.
pub(crate) fn enqueue_non_permission(
    hook_events: &HookEventSender,
    tool_actions: &mpsc::Sender<ToolAction>,
    tools: &ToolHandle,
    event: HookEvent,
    bytes: usize,
) -> bool {
    let name = event.hook_name();
    let action = tool_action_for(&event);
    let slot = match action {
        Some(_) => match tool_actions.try_reserve() {
            Ok(slot) => Some(slot),
            Err(_) => {
                return refuse(
                    hook_events,
                    format!("tool lifecycle queue full or closed for {name}"),
                );
            }
        },
        None => None,
    };
    if let Err(reason) = hook_events.try_send(event, bytes) {
        return refuse(
            hook_events,
            format!("hook event ingress failed for {name}: {reason}"),
        );
    }
    let (Some(slot), Some(action)) = (slot, action) else {
        return true;
    };
    if let ToolAction::Pre(pre) = &action {
        // Synchronous pool insert so a later PermissionRequest pairs with the tool at once.
        tools.register_tool_use_id(
            &pre.session_id,
            &pre.tool_name,
            &pre.tool_input,
            &pre.tool_use_id,
        );
    }
    slot.send(action);
    true
}

/// The tool lifecycle action an event implies, if any.
fn tool_action_for(event: &HookEvent) -> Option<ToolAction> {
    match event {
        HookEvent::PreToolUse(pre) => Some(ToolAction::Pre(pre.clone())),
        HookEvent::PostToolUse(done) => Some(ToolAction::Done(done.clone())),
        HookEvent::PostToolUseFailure(failed) => Some(ToolAction::Failed(failed.clone())),
        _ => None,
    }
}

/// Records the refusal as a session fault and returns `false` so the caller answers HTTP 503.
fn refuse(hook_events: &HookEventSender, reason: String) -> bool {
    hook_events.report_fault(reason);
    false
}

/// Builds an HTTP status/body for non-permission hook results without extra wrapper types.
pub(crate) fn hook_status_body(ok: bool) -> (axum::http::StatusCode, axum::Json<Value>) {
    let status = if ok {
        axum::http::StatusCode::OK
    } else {
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    };
    (status, axum::Json(json!({})))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use agent_client_protocol::v1::schema::{SessionId, SessionUpdate};
    use serde_json::json;
    use tokio::sync::{mpsc, oneshot};

    use super::{ToolAction, enqueue_non_permission, spawn_tool_worker};
    use crate::acp::hook_events::hook_event_channel;
    use crate::acp::hook_types::{HookEvent, PostToolUseFailureHook, PreToolUseHook};
    use crate::acp::outgoing::UpdateSender;
    use crate::acp::tools::ToolHandle;

    #[test]
    fn refused_tool_action_delivers_no_event() {
        let (hook_events, mut stream) = hook_event_channel(8);
        let (updates, _update_receiver) = mpsc::channel(8);
        let tools = ToolHandle::new(
            SessionId::new("session-refused"),
            UpdateSender::from_channel(updates),
            Duration::from_millis(1),
        );
        let (tool_actions, _queued_actions) = mpsc::channel(1);
        assert!(
            tool_actions
                .try_send(ToolAction::Failed(PostToolUseFailureHook::default()))
                .is_ok()
        );
        let pre = PreToolUseHook {
            session_id: "session-refused".to_owned(),
            tool_use_id: "toolu_refused".to_owned(),
            tool_name: "Bash".to_owned(),
            tool_input: json!({"command": "ls"}),
            ..PreToolUseHook::default()
        };
        let accepted = enqueue_non_permission(
            &hook_events,
            &tool_actions,
            &tools,
            HookEvent::PreToolUse(pre),
            64,
        );
        assert!(!accepted, "a full tool queue refuses the event");
        assert!(
            stream.try_recv().is_err(),
            "a refused event is not delivered"
        );
        assert!(
            stream.fault_reason().is_some(),
            "the refusal is recorded as a session fault"
        );
    }

    #[tokio::test]
    async fn a_barrier_is_answered_after_the_tool_actions_queued_before_it() {
        let (updates, mut update_receiver) = mpsc::channel(8);
        let tools = ToolHandle::new(
            SessionId::new("session-barrier"),
            UpdateSender::from_channel(updates),
            Duration::from_millis(1),
        );
        let (tool_actions, _worker) = spawn_tool_worker(tools);
        let pre = PreToolUseHook {
            session_id: "session-barrier".to_owned(),
            tool_use_id: "toolu_barrier".to_owned(),
            tool_name: "Bash".to_owned(),
            tool_input: json!({"command": "ls"}),
            ..PreToolUseHook::default()
        };
        assert!(tool_actions.send(ToolAction::Pre(pre)).await.is_ok());
        let (applied, done) = oneshot::channel();
        assert!(
            tool_actions
                .send(ToolAction::Barrier(applied))
                .await
                .is_ok()
        );
        assert!(done.await.is_ok(), "the worker answers the barrier");
        assert!(
            matches!(update_receiver.try_recv(), Ok(SessionUpdate::ToolCall(_))),
            "the pre-tool call is announced before the barrier is answered"
        );
    }
}
