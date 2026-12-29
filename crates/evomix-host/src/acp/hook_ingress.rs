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

pub(crate) fn spawn_tool_worker(
    tools: ToolHandle,
) -> (mpsc::UnboundedSender<ToolAction>, JoinHandle<()>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let handle = tokio::spawn(run_tool_worker(tools, receiver));
    (sender, handle)
}

async fn run_tool_worker(tools: ToolHandle, mut receiver: mpsc::UnboundedReceiver<ToolAction>) {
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
        "PreToolUse" => parse!(PreToolUseHook, PreToolUse),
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

/// Enqueues one non-permission event with non-blocking `try_send` and explicit overflow policy.
///
/// Returns `true` when the HTTP hook should answer `200 {}` and `false` (HTTP 503) when a
/// non-droppable event could not be delivered, in which case a session fault is also recorded.
pub(crate) fn enqueue_non_permission(
    hook_events: &HookEventSender,
    tool_actions: &mpsc::UnboundedSender<ToolAction>,
    tools: &ToolHandle,
    event: HookEvent,
) -> bool {
    let droppable = matches!(&event, HookEvent::MessageDisplay(display) if !display.is_final);
    if hook_events.try_send(event.clone()) {
        record_tool_action(tool_actions, tools, &event);
        return true;
    }
    if droppable {
        // Render chunks may be dropped under backpressure; the driver reconciles text from JSONL.
        return true;
    }
    hook_events.report_fault(format!(
        "hook event ingress failed for {} (queue full or stream closed)",
        event.hook_name()
    ));
    false
}

fn record_tool_action(
    tool_actions: &mpsc::UnboundedSender<ToolAction>,
    tools: &ToolHandle,
    event: &HookEvent,
) {
    match event {
        HookEvent::PreToolUse(pre) => {
            // Synchronous pool insert so a concurrent PermissionRequest pairs immediately.
            tools.register_tool_use_id(
                &pre.session_id,
                &pre.tool_name,
                &pre.tool_input,
                &pre.tool_use_id,
            );
            let _ = tool_actions.send(ToolAction::Pre(pre.clone()));
        }
        HookEvent::PostToolUse(done) => {
            let _ = tool_actions.send(ToolAction::Done(done.clone()));
        }
        HookEvent::PostToolUseFailure(failed) => {
            let _ = tool_actions.send(ToolAction::Failed(failed.clone()));
        }
        _ => {}
    }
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
