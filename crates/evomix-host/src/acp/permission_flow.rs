use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::{RequestPermissionRequest, ToolCallUpdate};
use evomix_protocol::Why;
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};

use self::questions::Questions;
use crate::acp::hook_types::PermissionRequestHook;
use crate::acp::hooks::HookReceiverConfig;
use crate::acp::permission_race::{RaceResult, race_request};
use crate::acp::permissions::{
    CANCELLED_MESSAGE, MULTI_QUESTION_GUIDANCE, PermissionChannel, PermissionContext,
    PermissionRequestHandle, PermissionTicket, TicketOutcome, deny_decision,
    is_unsupported_ask_user, multi_question_deny_reply, permission_hook_reply, permission_options,
    withdrawn_reply,
};
use crate::acp::tools::ToolHandle;
use crate::acp::work_folder::{WORK_FOLDER_META_KEY, WorkFolder};

mod changes;
pub(crate) mod elicitation;
mod form;
mod questions;
mod reads;
mod subagent;
pub(crate) mod terminal;
#[cfg(test)]
mod tests;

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

    fn cancel_outstanding(&self, channel: &dyn PermissionChannel, why: Why) {
        if self.cancel_sent.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(request_id) = lock(&self.acp_request_id).clone() {
            channel.cancel_request(&request_id, why);
        }
    }
}

pub(crate) struct FlowInner {
    config: HookReceiverConfig,
    channel: Arc<dyn PermissionChannel>,
    tools: ToolHandle,
    cancel_epoch: watch::Sender<u64>,
    active_count: AtomicUsize,
    /// Set by a turn cancel and cleared when that turn ends, so its late hooks are denied and later ones are asked.
    turn_cancelled: AtomicBool,
    /// The same for a cancel of what Claude Code has begun itself.
    own_work_cancelled: AtomicBool,
    /// How often a refusal has stopped Claude, which then hangs up on everything that it still asks.
    stops: AtomicUsize,
    pub(crate) work_folder: WorkFolder,
    pub closed: AtomicBool,
}

impl FlowInner {
    pub(crate) fn new(
        config: HookReceiverConfig,
        channel: Arc<dyn PermissionChannel>,
        tools: ToolHandle,
    ) -> Arc<Self> {
        let (cancel_epoch, _receiver) = watch::channel(0_u64);
        Arc::new(Self {
            config,
            channel,
            tools,
            cancel_epoch,
            active_count: AtomicUsize::new(0),
            turn_cancelled: AtomicBool::new(false),
            own_work_cancelled: AtomicBool::new(false),
            stops: AtomicUsize::new(0),
            work_folder: WorkFolder::default(),
            closed: AtomicBool::new(false),
        })
    }

    pub(crate) fn pending_count(&self) -> usize {
        self.active_count.load(Ordering::SeqCst)
    }

    pub(crate) fn cancel_all_pending(&self) {
        self.end_all_pending(&self.turn_cancelled);
    }

    pub(crate) fn cancel_own_work(self: &Arc<Self>) -> Stopping {
        self.end_all_pending(&self.own_work_cancelled);
        Stopping(self.clone())
    }

    /// The flag is set first, so a hook that subscribes after the epoch moves still sees it.
    fn end_all_pending(&self, cancelled: &AtomicBool) {
        cancelled.store(true, Ordering::SeqCst);
        self.cancel_epoch
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }

    pub(crate) fn begin_turn(&self) {
        self.turn_cancelled.store(false, Ordering::SeqCst);
    }

    pub(crate) fn end_turn(&self) {
        self.turn_cancelled.store(false, Ordering::SeqCst);
    }

    /// Whether nobody waits for an answer any more.
    fn is_over(&self) -> bool {
        let reasons = [&self.closed, &self.turn_cancelled, &self.own_work_cancelled];
        reasons.iter().any(|reason| reason.load(Ordering::SeqCst))
    }

    /// What the client can show as a form. `None` if it cannot, or if Claude asks nothing.
    fn questions_in(&self, tool: &str, input: &Value) -> Option<Questions> {
        let questions = self.config.forms.fields.then(|| Questions::of(tool, input));
        questions.flatten()
    }
}

/// Until this is dropped, Claude Code stops what it has begun itself, and nobody is asked.
pub(crate) struct Stopping(Arc<FlowInner>);

impl Drop for Stopping {
    fn drop(&mut self) {
        self.0.own_work_cancelled.store(false, Ordering::SeqCst);
    }
}

/// Always releases the active counter; runs disconnect cleanup only if `finished` was left false.
struct TicketGuard {
    flow: Arc<FlowInner>,
    shared: Arc<SharedTicket>,
    finished: bool,
    /// What it means if Claude Code hangs up.
    gone: Why,
    /// How often a refusal had stopped Claude before this hook. `None` in a subagent, which goes on then.
    stops_before: Option<usize>,
}

impl TicketGuard {
    fn new(flow: &Arc<FlowInner>, shared: Arc<SharedTicket>) -> Self {
        flow.active_count.fetch_add(1, Ordering::SeqCst);
        Self {
            flow: flow.clone(),
            shared,
            finished: false,
            gone: Why::Elsewhere,
            stops_before: Some(flow.stops.load(Ordering::SeqCst)),
        }
    }
}

impl Drop for TicketGuard {
    fn drop(&mut self) {
        self.flow.active_count.fetch_sub(1, Ordering::SeqCst);
        if self.finished {
            return;
        }
        let stops = self.flow.stops.load(Ordering::SeqCst);
        let was_stopped = self.stops_before.is_some_and(|before| before != stops);
        let why = if was_stopped || self.flow.is_over() {
            Why::Over
        } else {
            self.gone
        };
        // Its call can still run, for example after a yes in the terminal, so only its own end gives it a status.
        self.shared.cancel_outstanding(&*self.flow.channel, why);
    }
}

pub(crate) async fn run_permission(flow: Arc<FlowInner>, hook: PermissionRequestHook) -> Value {
    if subagent::is_subagent_request(&hook) {
        return subagent::run_subagent_permission(flow, hook).await;
    }
    let shared = Arc::new(SharedTicket::new());
    let mut guard = TicketGuard::new(&flow, shared);
    if flow.closed.load(Ordering::SeqCst) {
        guard.finished = true;
        return permission_hook_reply(deny_decision(CLOSED_DENY_MESSAGE, false));
    }

    let (tool, input) = (&hook.tool_name, &hook.tool_input);
    if is_unsupported_ask_user(tool, input) && flow.questions_in(tool, input).is_none() {
        deny_unsupported_question(&flow, &hook).await;
        guard.finished = true;
        return multi_question_deny_reply();
    }

    let context = permission_context_of(&hook);

    let mut cancel_rx = flow.cancel_epoch.subscribe();
    let prepared = flow
        .tools
        .prepare_permission(&hook)
        .await
        .inspect_err(|error| {
            tracing::warn!(%error, "permission request could not be shown as a tool call");
        });
    let Ok((tool_id, tool_update)) = prepared else {
        guard.finished = true;
        return permission_hook_reply(deny_decision(FORWARD_FAILURE_MESSAGE, false));
    };

    let request = permission_request(&flow, &context, tool_update);
    let wait = Wait {
        ended: flow.tools.watch_call_end(&tool_id),
        cancel_rx: &mut cancel_rx,
        guard: &guard,
    };
    let outcome = run_standard_permission(&flow, &context, request, wait).await;
    let shared = guard.shared.clone();
    let http_body = apply_outcome(&flow, &shared, &tool_id, outcome).await;
    guard.finished = true;
    http_body
}

fn permission_context_of(hook: &PermissionRequestHook) -> PermissionContext {
    PermissionContext {
        cwd: hook.cwd.clone(),
        mcp_server: hook.extra.get("mcp_server").cloned(),
        tool_name: hook.tool_name.clone(),
        tool_input: hook.tool_input.clone(),
        options: permission_options(hook),
    }
}

fn permission_request(
    flow: &FlowInner,
    context: &PermissionContext,
    tool_update: ToolCallUpdate,
) -> RequestPermissionRequest {
    let mut meta = context.meta();
    if let Some(folder) = flow.work_folder.get() {
        meta.insert(WORK_FOLDER_META_KEY.to_owned(), json!(folder));
    }
    RequestPermissionRequest::new(
        flow.config.session_id.clone(),
        tool_update,
        context.options.clone(),
    )
    .meta(meta)
}

fn fallback_cancel_outcome() -> TicketOutcome {
    TicketOutcome {
        http_body: Some(permission_hook_reply(deny_decision(
            CANCELLED_MESSAGE,
            false,
        ))),
        withdraws: Some(Why::Over),
        tool_allowed: false,
        tool_message: CANCELLED_MESSAGE.to_owned(),
        call_ended: false,
        ends_turn: false,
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

/// What can end the wait for an answer.
struct Wait<'hook> {
    cancel_rx: &'hook mut watch::Receiver<u64>,
    guard: &'hook TicketGuard,
    /// The call that waits has ended.
    ended: oneshot::Receiver<Why>,
}

impl Wait<'_> {
    /// `answer` settles the ticket with what the client has answered.
    async fn settle<Answer>(
        mut self,
        flow: &FlowInner,
        mut handle: PermissionRequestHandle<Answer>,
        answer: impl FnOnce(&mut PermissionTicket, Result<Answer, AcpError>) -> Option<TicketOutcome>,
    ) -> TicketOutcome {
        *lock(&self.guard.shared.acp_request_id) = Some(handle.request_id.clone());
        let mut ticket = PermissionTicket::new();
        match race_request(
            flow.config.approval_expiry,
            &mut handle.response,
            self.cancel_rx,
            &mut self.ended,
        )
        .await
        {
            RaceResult::Response(result) => answer(&mut ticket, result),
            RaceResult::Cancelled => ticket.cancel(),
            RaceResult::Expired => ticket.expire(),
            RaceResult::Ended(why) => ticket.withdraw(why),
        }
        .unwrap_or_else(fallback_cancel_outcome)
    }
}

async fn run_standard_permission(
    flow: &FlowInner,
    context: &PermissionContext,
    mut request: RequestPermissionRequest,
    wait: Wait<'_>,
) -> TicketOutcome {
    if flow.is_over() {
        return fallback_cancel_outcome();
    }
    let questions = flow.questions_in(&context.tool_name, &context.tool_input);
    let look_at_disk = async {
        if questions.is_none() {
            reads::add_place(&mut request, context, flow.config.home.as_deref()).await;
            changes::add_difference(&mut request, context).await;
        }
    };
    // Asked after that, because a cancelled turn can end while the disk is slow.
    tokio::select! {
        biased;
        _ = wait.cancel_rx.changed() => return fallback_cancel_outcome(),
        () = look_at_disk => {}
    }
    if let Some(questions) = questions {
        let handle = flow.channel.send_form(questions.form(&request));
        return wait
            .settle(flow, handle, |ticket, result| {
                ticket.answer(questions.decision(&context.tool_input, result, &request))
            })
            .await;
    }
    let handle = flow.channel.send_permission_request(request);
    wait.settle(flow, handle, |ticket, result| {
        ticket.settle_response(&result, context)
    })
    .await
}

/// Sends cancel notifications and tool status updates before the HTTP hook reply leaves the socket.
async fn apply_outcome(
    flow: &FlowInner,
    shared: &SharedTicket,
    tool_id: &str,
    outcome: TicketOutcome,
) -> Value {
    if let Some(why) = outcome.withdraws {
        shared.cancel_outstanding(&*flow.channel, why);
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
        flow.tools.end_server_call(tool_id);
        flow.tools
            .complete_tool(tool_id, true, &outcome.tool_message, None)
            .await;
        if flow.tools.flush().await.is_err() {
            tracing::warn!("the rejected tool's final status could not reach the client");
        }
    }
    // At the last moment, because Claude Code can ask for something else until it has this reply.
    if outcome.ends_turn {
        flow.stops.fetch_add(1, Ordering::SeqCst);
    }
    outcome
        .http_body
        .unwrap_or_else(|| permission_hook_reply(deny_decision(CANCELLED_MESSAGE, false)))
}
