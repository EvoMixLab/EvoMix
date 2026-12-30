use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::acp::hook_types::{
    HookEvent, HookEventSender, InterruptHook, MessageDisplayHook, PermissionDeniedHook,
    PostToolUseFailureHook, PostToolUseHook, PreToolUseHook, SessionStartHook, StopFailureHook,
    StopHook, SubagentStartHook, SubagentStopHook, UserPromptSubmitHook,
};
use crate::acp::tools::{ToolHandle, tool_response_text};

pub(crate) enum ToolAction {
    Pre(PreToolUseHook),
    Done(PostToolUseHook),
    Failed(PostToolUseFailureHook),
    Denied(PermissionDeniedHook),
    /// The turn of this prompt id ended; its open calls close here, before any later action is applied.
    TurnEnded(String),
    /// Answered once every action queued before it has been applied.
    Barrier(oneshot::Sender<()>),
}

/// A tool action and the byte charge it holds until the tool worker has applied it.
pub(crate) struct QueuedAction {
    action: ToolAction,
    _charge: Option<OwnedSemaphorePermit>,
}

impl QueuedAction {
    pub(crate) fn new(action: ToolAction, charge: OwnedSemaphorePermit) -> Self {
        Self {
            action,
            _charge: Some(charge),
        }
    }

    /// For an action that holds no payload, such as a barrier.
    pub(crate) fn uncharged(action: ToolAction) -> Self {
        Self {
            action,
            _charge: None,
        }
    }
}

/// Pending tool lifecycle actions; a full queue refuses the action (HTTP 503) instead of growing.
pub(crate) const TOOL_ACTION_CAPACITY: usize = 1024;

pub(crate) fn spawn_tool_worker(tools: ToolHandle) -> (mpsc::Sender<QueuedAction>, JoinHandle<()>) {
    let (sender, receiver) = mpsc::channel(TOOL_ACTION_CAPACITY);
    let handle = tokio::spawn(run_tool_worker(tools, receiver));
    (sender, handle)
}

async fn run_tool_worker(tools: ToolHandle, mut receiver: mpsc::Receiver<QueuedAction>) {
    while let Some(queued) = receiver.recv().await {
        match queued.action {
            ToolAction::Pre(pre) => {
                tools
                    .record_pre_tool_for_prompt(
                        &pre.session_id,
                        &pre.tool_use_id,
                        &pre.tool_name,
                        &pre.tool_input,
                        pre.prompt_id.as_deref(),
                    )
                    .await;
            }
            ToolAction::TurnEnded(prompt_id) => {
                tools.end_prompt_turn(&prompt_id).await;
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
            ToolAction::Denied(denied) => {
                let raw = json!({"reason": denied.reason});
                tools
                    .complete_tool(&denied.tool_use_id, true, &denied.reason, Some(raw))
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
        // Without an id the denial cannot close its tool.
        "PermissionDenied" => serde_json::from_slice::<PermissionDeniedHook>(body)
            .ok()
            .filter(|denied| !denied.tool_use_id.is_empty())
            .map(HookEvent::PermissionDenied),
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

/// Enqueues one non-permission event without blocking. The tool slot and the action's byte charge are taken
/// before the event is delivered, so `false` (HTTP 503, with a session fault recorded) leaves neither an event
/// nor a tool action behind; an event that does not fit the stream waits in the ordered overflow instead.
pub(crate) fn enqueue_non_permission(
    hook_events: &HookEventSender,
    tool_actions: &mpsc::Sender<QueuedAction>,
    tools: &ToolHandle,
    event: HookEvent,
    bytes: usize,
) -> bool {
    let name = event.hook_name();
    let Some(action) = tool_action_for(&event) else {
        return match hook_events.try_send(event, bytes) {
            Ok(()) => true,
            Err(reason) => refuse(
                hook_events,
                format!("hook event ingress failed for {name}: {reason}"),
            ),
        };
    };
    let Ok(slot) = tool_actions.try_reserve() else {
        return refuse(
            hook_events,
            format!("tool lifecycle queue full or closed for {name}"),
        );
    };
    // The action keeps its own copy of the payload, so it holds the same bytes until the worker applies it.
    let charge = match hook_events.charge(bytes) {
        Ok(charge) => charge,
        Err(reason) => {
            return refuse(
                hook_events,
                format!("tool lifecycle ingress failed for {name}: {reason}"),
            );
        }
    };
    if let Err(reason) = hook_events.try_send(event, bytes) {
        return refuse(
            hook_events,
            format!("hook event ingress failed for {name}: {reason}"),
        );
    }
    if let ToolAction::Pre(pre) = &action {
        // Synchronous pool insert so a later PermissionRequest pairs with the tool at once.
        tools.register_tool_use_id(
            &pre.session_id,
            &pre.tool_name,
            &pre.tool_input,
            &pre.tool_use_id,
        );
    }
    slot.send(QueuedAction::new(action, charge));
    true
}

/// The tool lifecycle action an event implies, if any.
fn tool_action_for(event: &HookEvent) -> Option<ToolAction> {
    match event {
        HookEvent::PreToolUse(pre) => Some(ToolAction::Pre(pre.clone())),
        HookEvent::PostToolUse(done) => Some(ToolAction::Done(done.clone())),
        HookEvent::PostToolUseFailure(failed) => Some(ToolAction::Failed(failed.clone())),
        HookEvent::PermissionDenied(denied) => Some(ToolAction::Denied(denied.clone())),
        HookEvent::Stop(_) | HookEvent::StopFailure(_) | HookEvent::Interrupt(_) => event
            .prompt_id()
            .map(|prompt_id| ToolAction::TurnEnded(prompt_id.to_owned())),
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
mod tests;
