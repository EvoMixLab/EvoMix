use serde_json::{Value, json};
use tokio::sync::mpsc;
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

/// Enqueues one non-permission event without blocking. Events that do not fit wait in the ordered
/// overflow, so none is dropped; `false` (HTTP 503) means the event was refused and a session fault
/// was recorded.
pub(crate) fn enqueue_non_permission(
    hook_events: &HookEventSender,
    tool_actions: &mpsc::Sender<ToolAction>,
    tools: &ToolHandle,
    event: HookEvent,
    bytes: usize,
) -> bool {
    if let Err(reason) = hook_events.try_send(event.clone(), bytes) {
        hook_events.report_fault(format!(
            "hook event ingress failed for {}: {reason}",
            event.hook_name()
        ));
        return false;
    }
    if record_tool_action(tool_actions, tools, &event) {
        return true;
    }
    hook_events.report_fault(format!(
        "tool lifecycle queue full or closed for {}",
        event.hook_name()
    ));
    false
}

/// Returns `false` when the tool action was refused, so the caller can fail the request.
fn record_tool_action(
    tool_actions: &mpsc::Sender<ToolAction>,
    tools: &ToolHandle,
    event: &HookEvent,
) -> bool {
    match event {
        HookEvent::PreToolUse(pre) => {
            // Synchronous pool insert so a concurrent PermissionRequest pairs immediately.
            tools.register_tool_use_id(
                &pre.session_id,
                &pre.tool_name,
                &pre.tool_input,
                &pre.tool_use_id,
            );
            queue_tool_action(tool_actions, ToolAction::Pre(pre.clone()))
        }
        HookEvent::PostToolUse(done) => {
            queue_tool_action(tool_actions, ToolAction::Done(done.clone()))
        }
        HookEvent::PostToolUseFailure(failed) => {
            queue_tool_action(tool_actions, ToolAction::Failed(failed.clone()))
        }
        _ => true,
    }
}

/// Never waits: a full queue is reported to the caller instead of blocking the HTTP handler.
pub(crate) fn queue_tool_action(
    tool_actions: &mpsc::Sender<ToolAction>,
    action: ToolAction,
) -> bool {
    tool_actions.try_send(action).is_ok()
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
    use super::{ToolAction, queue_tool_action};
    use crate::acp::hook_types::PostToolUseFailureHook;
    use tokio::sync::mpsc;

    #[test]
    fn full_tool_queue_refuses_the_action_instead_of_growing() {
        let (sender, _receiver) = mpsc::channel(1);
        let failed = PostToolUseFailureHook::default();
        assert!(queue_tool_action(
            &sender,
            ToolAction::Failed(failed.clone())
        ));
        assert!(
            !queue_tool_action(&sender, ToolAction::Failed(failed)),
            "a second action must be refused while the queue is full"
        );
    }
}
