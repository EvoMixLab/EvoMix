use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use agent_client_protocol::v1::schema::{RequestPermissionRequest, SessionId, ToolCallUpdate};
use serde_json::Value;
use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::acp::hook_types::PermissionRequestHook;
use crate::acp::permission_race::{RaceResult, ShowResult, race_request, race_show};
use crate::acp::permissions::{
    CANCELLED_MESSAGE, MULTI_QUESTION_GUIDANCE, PermissionChannel, PermissionContext,
    PermissionTicket, TicketOutcome, deny_decision, is_unsupported_ask_user,
    multi_question_deny_reply, permission_hook_reply, permission_options, withdrawn_reply,
};
use crate::acp::tools::{CallEnd, ToolHandle};

mod subagent;
pub(crate) mod terminal;

pub(crate) const CLOSED_DENY_MESSAGE: &str = "Session closed";
const FORWARD_FAILURE_MESSAGE: &str = "Permission request could not be forwarded to the client";

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shared per-hook state used by the future-drop guard when the HTTP client disconnects.
pub(crate) struct SharedTicket {
    acp_request_id: Mutex<Option<Value>>,
    cancel_sent: AtomicBool,
}

impl SharedTicket {
    fn new() -> Self {
        Self {
            acp_request_id: Mutex::new(None),
            cancel_sent: AtomicBool::new(false),
        }
    }

    fn cancel_outstanding(&self, channel: &dyn PermissionChannel) {
        if self.cancel_sent.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(request_id) = lock(&self.acp_request_id).clone() {
            channel.cancel_request(&request_id);
        }
    }
}

pub(crate) struct FlowInner {
    session_id: SessionId,
    channel: Arc<dyn PermissionChannel>,
    tools: ToolHandle,
    approval_expiry: Duration,
    cancel_epoch: watch::Sender<u64>,
    active_count: AtomicUsize,
    /// Set by a turn cancel and cleared when that turn ends, so its late hooks are denied and later ones are asked.
    turn_cancelled: AtomicBool,
    pub closed: AtomicBool,
}

impl FlowInner {
    pub(crate) fn new(
        session_id: SessionId,
        channel: Arc<dyn PermissionChannel>,
        tools: ToolHandle,
        approval_expiry: Duration,
    ) -> Arc<Self> {
        let (cancel_epoch, _receiver) = watch::channel(0_u64);
        Arc::new(Self {
            session_id,
            channel,
            tools,
            approval_expiry,
            cancel_epoch,
            active_count: AtomicUsize::new(0),
            turn_cancelled: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        })
    }

    pub(crate) fn pending_count(&self) -> usize {
        self.active_count.load(Ordering::SeqCst)
    }

    pub(crate) fn cancel_all_pending(&self) {
        // The flag is set first, so a hook that subscribes after the epoch moves still sees it.
        self.turn_cancelled.store(true, Ordering::SeqCst);
        self.cancel_epoch
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }

    pub(crate) fn begin_turn(&self) {
        self.turn_cancelled.store(false, Ordering::SeqCst);
    }

    pub(crate) fn end_turn(&self) {
        self.turn_cancelled.store(false, Ordering::SeqCst);
    }
}

/// Always releases the active counter; runs disconnect cleanup only if `finished` was left false.
struct TicketGuard {
    flow: Arc<FlowInner>,
    shared: Arc<SharedTicket>,
    finished: bool,
}

impl TicketGuard {
    fn new(flow: &Arc<FlowInner>, shared: Arc<SharedTicket>) -> Self {
        flow.active_count.fetch_add(1, Ordering::SeqCst);
        Self {
            flow: flow.clone(),
            shared,
            finished: false,
        }
    }
}

impl Drop for TicketGuard {
    fn drop(&mut self) {
        self.flow.active_count.fetch_sub(1, Ordering::SeqCst);
        if self.finished {
            return;
        }
        // Its call can still run, for example after a yes in the terminal, so only its own end gives it a status.
        self.shared.cancel_outstanding(&*self.flow.channel);
    }
}

pub(crate) async fn run_permission(flow: Arc<FlowInner>, hook: PermissionRequestHook) -> Value {
    if subagent::is_subagent_request(&hook) {
        return subagent::run_subagent_permission(flow, hook).await;
    }
    // Subscribed before the ticket counts as pending, so a cancel that follows that count always wakes the wait.
    let mut cancel_rx = flow.cancel_epoch.subscribe();
    let shared = Arc::new(SharedTicket::new());
    let mut guard = TicketGuard::new(&flow, shared);
    if flow.closed.load(Ordering::SeqCst) {
        guard.finished = true;
        return permission_hook_reply(deny_decision(CLOSED_DENY_MESSAGE, false));
    }

    if is_unsupported_ask_user(&hook.tool_name, &hook.tool_input) {
        deny_unsupported_question(&flow, &hook).await;
        guard.finished = true;
        return multi_question_deny_reply();
    }

    let context = permission_context_of(&hook);

    let showing = race_show(
        flow.approval_expiry,
        flow.tools.prepare_permission(&hook),
        &mut cancel_rx,
    )
    .await;
    let (tool_id, tool_update) = match shown_or_reply(&flow, showing) {
        Ok(shown) => shown,
        Err(reply) => {
            guard.finished = true;
            return reply;
        }
    };

    let request = permission_request(&flow, &context, tool_update);
    let ended = flow.tools.watch_call_end(&tool_id);
    let outcome =
        run_standard_permission(&flow, &context, request, &mut cancel_rx, &guard, ended).await;
    let shared = guard.shared.clone();
    let http_body = apply_outcome(&flow, &shared, &tool_id, outcome).await;
    guard.finished = true;
    http_body
}

/// The shown call, or the hook's reply when it was not shown: it failed, the client did not take it in time,
/// or a cancel or close came first. A cancelled question has no call to complete, because it was never shown.
fn shown_or_reply(
    flow: &FlowInner,
    showing: ShowResult<Result<(String, ToolCallUpdate), DriverError>>,
) -> Result<(String, ToolCallUpdate), Value> {
    match showing {
        ShowResult::Shown(Ok(shown)) => Ok(shown),
        ShowResult::Shown(Err(error)) => {
            tracing::warn!(%error, "permission request could not be shown as a tool call");
            Err(permission_hook_reply(deny_decision(
                FORWARD_FAILURE_MESSAGE,
                false,
            )))
        }
        ShowResult::Expired => {
            tracing::warn!("the client did not take the permission request within its expiry");
            Err(permission_hook_reply(deny_decision(
                FORWARD_FAILURE_MESSAGE,
                false,
            )))
        }
        ShowResult::Cancelled => {
            let message = if flow.closed.load(Ordering::SeqCst) {
                CLOSED_DENY_MESSAGE
            } else {
                CANCELLED_MESSAGE
            };
            Err(permission_hook_reply(deny_decision(message, false)))
        }
    }
}

fn permission_context_of(hook: &PermissionRequestHook) -> PermissionContext {
    PermissionContext {
        tool_name: hook.tool_name.clone(),
        tool_input: hook.tool_input.clone(),
        suggestions: hook.permission_suggestions.clone(),
        options: permission_options(
            &hook.tool_name,
            &hook.tool_input,
            &hook.permission_suggestions,
        ),
    }
}

fn permission_request(
    flow: &FlowInner,
    context: &PermissionContext,
    tool_update: ToolCallUpdate,
) -> RequestPermissionRequest {
    RequestPermissionRequest::new(
        flow.session_id.clone(),
        tool_update,
        context.options.clone(),
    )
}

fn fallback_cancel_outcome() -> TicketOutcome {
    TicketOutcome {
        http_body: Some(permission_hook_reply(deny_decision(
            CANCELLED_MESSAGE,
            false,
        ))),
        cancel_acp_request: true,
        tool_allowed: false,
        tool_message: CANCELLED_MESSAGE.to_owned(),
        call_ended: false,
    }
}

async fn deny_unsupported_question(flow: &FlowInner, hook: &PermissionRequestHook) {
    match flow.tools.prepare_permission(hook).await {
        Ok((tool_id, _)) => {
            flow.tools
                .complete_tool(&tool_id, true, MULTI_QUESTION_GUIDANCE, None)
                .await;
            if let Err(error) = flow.tools.flush().await {
                tracing::warn!(%error, "flush after permission tool completion failed");
            }
        }
        Err(error) => {
            tracing::warn!(%error, "unsupported question could not be shown as a tool call");
        }
    }
}

async fn run_standard_permission(
    flow: &FlowInner,
    context: &PermissionContext,
    request: RequestPermissionRequest,
    cancel_rx: &mut watch::Receiver<u64>,
    guard: &TicketGuard,
    mut ended: CallEnd,
) -> TicketOutcome {
    if flow.closed.load(Ordering::SeqCst) || flow.turn_cancelled.load(Ordering::SeqCst) {
        return fallback_cancel_outcome();
    }
    let mut handle = flow.channel.send_permission_request(request);
    *lock(&guard.shared.acp_request_id) = Some(handle.request_id.clone());
    let mut ticket = PermissionTicket::new();
    match race_request(
        flow.approval_expiry,
        &mut handle.response,
        cancel_rx,
        &mut ended,
    )
    .await
    {
        RaceResult::Response(result) => ticket.settle_response(&result, context),
        RaceResult::Cancelled => ticket.cancel(),
        RaceResult::Expired => ticket.expire(),
        RaceResult::Ended => ticket.withdraw(),
    }
    .unwrap_or_else(fallback_cancel_outcome)
}

/// Sends cancel notifications and tool status updates before the HTTP hook reply leaves the socket.
async fn apply_outcome(
    flow: &FlowInner,
    shared: &SharedTicket,
    tool_id: &str,
    outcome: TicketOutcome,
) -> Value {
    if outcome.cancel_acp_request {
        shared.cancel_outstanding(&*flow.channel);
    }
    if outcome.call_ended {
        // The call ended on its own, so its status is final and nothing more is written to it.
    } else if outcome.tool_allowed {
        if !flow.tools.mark_in_progress(tool_id).await {
            // The call ended before the answer could start it, so the question is withdrawn as well.
            return withdrawn_reply();
        }
        if flow.tools.flush().await.is_err() {
            return permission_hook_reply(deny_decision(FORWARD_FAILURE_MESSAGE, false));
        }
    } else {
        flow.tools
            .complete_tool(tool_id, true, &outcome.tool_message, None)
            .await;
        if flow.tools.flush().await.is_err() {
            tracing::warn!("the rejected tool's final status could not reach the client");
        }
    }
    outcome
        .http_body
        .unwrap_or_else(|| permission_hook_reply(deny_decision(CANCELLED_MESSAGE, false)))
}
