use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::RequestCancellation;
use agent_client_protocol::v1::{Responder, schema::PromptResponse};
use agent_client_protocol::{Error as AcpError, v1::schema::ContentBlock};
use serde_json::Value;
use tokio::sync::watch;

use crate::acp::agent_end::IGNORED_CANCEL_DETAIL;
use crate::acp::driver::{DriverError, DriverErrorKind, TurnOutcome};
use crate::acp::error::{agent_end_detail, from_driver_error_naming, hook_fault};
use crate::acp::outbound_budget::OutboundBudget;
use crate::acp::router::AcpServerConfig;
use crate::acp::router_requests::respond;
use crate::acp::session_entry::{SessionEntry, lock};
use crate::acp::turn_control::TurnControl;

pub(crate) struct PromptJob {
    pub entry: Arc<SessionEntry>,
    pub slot: Arc<TurnControl>,
    pub cancel_rx: watch::Receiver<bool>,
    pub cancellation: RequestCancellation,
    pub blocks: Vec<ContentBlock>,
}

impl PromptJob {
    /// Whether the client has stopped the turn or closed its session. That the session is closed says less, because the
    /// server also closes it for a driver that ignores a cancel, and then the turn keeps its own reason.
    fn stopped_by_client(&self) -> bool {
        self.slot.stopped_by_client.load(Ordering::SeqCst) || self.cancellation.is_cancelled()
    }
}

enum TurnPhase {
    Finished(Result<TurnOutcome, DriverError>),
    Cancelled,
    /// The session recorded a hook fault while the turn ran, so the turn ends with that reason.
    Faulted(String),
}

/// What tells the calls of a turn from those of other work, taken when the turn starts.
struct TurnStart {
    /// The turn-end hooks that had come by then.
    turn_ends: u64,
    /// The turns that already had calls, such as work that Claude Code has begun by itself.
    others: HashSet<String>,
}

struct EndedTurn {
    phase: TurnPhase,
    /// The turn that the driver's answer names, when the answer has arrived in time.
    answered_turn: Option<String>,
    /// What the driver has said about the end of Claude Code, if that has ended its prompt. The answer may not say it.
    agent_end: Option<String>,
}

impl From<TurnPhase> for EndedTurn {
    fn from(phase: TurnPhase) -> Self {
        Self {
            phase,
            answered_turn: None,
            agent_end: None,
        }
    }
}

async fn wait_cancel_flag(cancel_rx: &mut watch::Receiver<bool>) {
    while !*cancel_rx.borrow() {
        if cancel_rx.changed().await.is_err() {
            break;
        }
    }
}

/// Resolves with the session's hook fault; once the hook stream is gone no fault can arrive, so it never resolves.
async fn wait_fault(fault_rx: &mut watch::Receiver<Option<String>>) -> String {
    loop {
        if let Some(reason) = fault_rx.borrow_and_update().clone() {
            return reason;
        }
        if fault_rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

pub(crate) fn spawn_prompt(
    job: PromptJob,
    responder: Responder<Value>,
    config: AcpServerConfig,
    outbound: OutboundBudget,
) {
    tokio::spawn(async move {
        // Clears the turn if this task is dropped or panics before it answers, so the session is not blocked.
        let slot_guard = TurnSlotGuard {
            entry: job.entry.clone(),
            slot: job.slot.clone(),
        };
        let EndedTurn {
            phase, agent_end, ..
        } = run_turn(&job, &config).await;
        let said_fault = answer_turn(&job, phase, agent_end, &outbound, responder).await;
        job.entry.prompt_answered(said_fault).await;
        drop(slot_guard);
    });
}

/// Clears the turn of a prompt task that ends without an answer.
struct TurnSlotGuard {
    entry: Arc<SessionEntry>,
    slot: Arc<TurnControl>,
}

impl Drop for TurnSlotGuard {
    fn drop(&mut self) {
        self.entry.finish_turn(&self.slot);
    }
}

/// Sends the answer of a turn. The turn stays registered until the answer is queued, so a stop that
/// the client sends in the last moment still counts, and a stop that arrives after the answer does not.
async fn answer_turn(
    job: &PromptJob,
    phase: TurnPhase,
    agent_end: Option<String>,
    outbound: &OutboundBudget,
    responder: Responder<Value>,
) -> bool {
    let mut stopped = job.stopped_by_client();
    let mut notice_sent = false;
    let mut turn = loop {
        let says_end = !stopped && matches!(phase, TurnPhase::Finished(_));
        if !notice_sent
            && !says_end
            && let Some(detail) = agent_end.as_deref()
        {
            job.entry.say_agent_end(detail).await;
            notice_sent = true;
        }
        let guard = lock(&job.entry.turn);
        let now = job.stopped_by_client();
        if now == stopped {
            break guard;
        }
        stopped = now;
    };
    // A turn the client stopped is answered `cancelled`, so no answer has said the fault and its notice must follow.
    let said_fault = !stopped && matches!(phase, TurnPhase::Faulted(_));
    // Read after the notices above were flushed, so the loss of the last updates is settled by now.
    let updates_lost = job.entry.loss.lost_by_now();
    let response = turn_result(phase, stopped, &job.entry.session_id.0, updates_lost)
        .and_then(encode_prompt_outcome);
    respond(outbound, responder, response);
    job.entry.finish_turn_holding(&mut turn, &job.slot);
    drop(turn);
    said_fault
}

/// Returns once the last updates of the turn have gone out.
async fn run_turn(job: &PromptJob, config: &AcpServerConfig) -> EndedTurn {
    let mut cancel_rx = job.cancel_rx.clone();
    // Hooks queued before this turn are applied first, so the count taken here only sees turn ends of this turn.
    job.entry.hooks.settle_tool_actions().await;
    let before = TurnStart {
        turn_ends: job.entry.tools.turn_ends(),
        others: job.entry.tools.turns_with_calls(),
    };
    let ended = run_driver_phase(job, config, &mut cancel_rx).await;
    let cancelled = matches!(ended.phase, TurnPhase::Cancelled) || job.stopped_by_client();
    flush_turn_updates(job, cancelled, &before, ended.answered_turn.as_deref()).await;
    ended
}

/// Runs the driver prompt; a driver that ignores cancel past the fallback has its session closed.
async fn run_driver_phase(
    job: &PromptJob,
    config: &AcpServerConfig,
    cancel_rx: &mut watch::Receiver<bool>,
) -> EndedTurn {
    // Checked before the driver is called: a refused hook never reached the session, so it cannot run another turn.
    if let Some(reason) = job.entry.hook_fault_reason() {
        return TurnPhase::Faulted(reason).into();
    }
    if let Some(ended) = settle_own_work_cancels(job, config.cancel_fallback).await {
        return ended;
    }
    let session = job.entry.driver_session.clone();
    let blocks = job.blocks.clone();
    // On a task of its own, so a panic of the driver becomes an error instead of a turn that never answers.
    let Some(mut prompt) = job
        .slot
        .start_driver_prompt(|| tokio::spawn(async move { session.prompt(blocks).await }))
    else {
        return TurnPhase::Cancelled.into();
    };

    let phase = select_turn_phase(job, cancel_rx, &mut prompt).await;
    let (healthy, late_result) = if matches!(phase, TurnPhase::Finished(_)) {
        let cancel_settled = settle_driver_cancel(job, config.cancel_fallback).await;
        (cancel_settled, None)
    } else {
        // The prompt keeps being polled while cancel is delivered, since a driver may need it to accept cancel.
        let (cancel_settled, prompt_ended) = tokio::join!(
            settle_driver_cancel(job, config.cancel_fallback),
            tokio::time::timeout(config.cancel_fallback, &mut prompt),
        );
        if prompt_ended.is_err() {
            prompt.abort();
        }
        (
            cancel_settled && prompt_ended.is_ok(),
            prompt_ended.ok().map(prompt_result),
        )
    };
    let result = match &phase {
        TurnPhase::Finished(result) => Some(result),
        TurnPhase::Cancelled | TurnPhase::Faulted(_) => late_result.as_ref(),
    };
    let answered_turn = result.and_then(answered_by);
    let mut agent_end = result.and_then(|result| reported_end(job, result));
    if !healthy {
        tracing::warn!("driver ignored cancel past the fallback; closing its session");
        let detail = agent_end.as_deref().unwrap_or(IGNORED_CANCEL_DETAIL);
        let is_said = job
            .entry
            .end_after_ignored_cancel(result.is_some(), detail)
            .await;
        agent_end = agent_end.filter(|_| !is_said);
    }
    EndedTurn {
        phase,
        answered_turn,
        agent_end,
    }
}

/// Waits for the cancels of work Claude Code started itself, so a cancel cannot reach the prompt
/// that follows it. A driver that is too slow is closed, and the prompt ends with Claude Code.
async fn settle_own_work_cancels(job: &PromptJob, cancel_fallback: Duration) -> Option<EndedTurn> {
    if job.entry.settle_own_work_cancels(cancel_fallback).await {
        return None;
    }
    tracing::warn!("driver ignored cancel past the fallback; closing its session");
    job.entry
        .end_after_ignored_cancel(false, IGNORED_CANCEL_DETAIL)
        .await;
    let error = DriverError::new(
        DriverErrorKind::General,
        IGNORED_CANCEL_DETAIL.to_owned(),
        String::new(),
        Some("agent_ended".to_owned()),
    );
    Some(TurnPhase::Finished(Err(error)).into())
}

/// The turn that a driver answer names, if it names one.
fn answered_by(result: &Result<TurnOutcome, DriverError>) -> Option<String> {
    match result {
        Ok(outcome) => outcome.prompt_id().map(str::to_owned),
        Err(error) => error.prompt_id().map(str::to_owned),
    }
}

/// Nobody has to be told of the end of a session that the client itself has closed.
fn reported_end(job: &PromptJob, result: &Result<TurnOutcome, DriverError>) -> Option<String> {
    let error = result.as_ref().err()?;
    agent_end_detail(error).filter(|_| !job.entry.is_closed())
}

/// Waits until no driver cancel is in flight, so one cannot reach a later turn; false if the driver is too slow.
async fn settle_driver_cancel(job: &PromptJob, cancel_fallback: Duration) -> bool {
    while let Some(cancel) = job.slot.finish_driver_prompt() {
        match tokio::time::timeout(cancel_fallback, cancel).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "driver cancel task failed"),
            Err(_) => return false,
        }
    }
    true
}

/// The answer of the driver's prompt task; a panic of the driver becomes an error the prompt can report.
fn prompt_result(
    result: Result<Result<TurnOutcome, DriverError>, tokio::task::JoinError>,
) -> Result<TurnOutcome, DriverError> {
    match result {
        Ok(result) => result,
        Err(error) if error.is_panic() => Err(DriverError::general(
            "The driver panicked while answering the prompt, so the turn ended without an answer.",
        )),
        Err(error) => Err(DriverError::general(format!(
            "The driver's prompt task ended before it answered: {error}"
        ))),
    }
}

async fn select_turn_phase<F>(
    job: &PromptJob,
    cancel_rx: &mut watch::Receiver<bool>,
    prompt_future: &mut F,
) -> TurnPhase
where
    F: Future<Output = Result<Result<TurnOutcome, DriverError>, tokio::task::JoinError>> + Unpin,
{
    let mut fault_rx = job.entry.hook_faults.clone();
    tokio::select! {
        biased;
        _ = wait_cancel_flag(cancel_rx) => {
            job.entry.tools.note_cancel();
            job.entry.trigger_cancel(&job.slot);
            TurnPhase::Cancelled
        }
        _ = job.cancellation.cancelled() => {
            job.entry.tools.note_cancel();
            job.entry.trigger_cancel(&job.slot);
            TurnPhase::Cancelled
        }
        reason = wait_fault(&mut fault_rx) => {
            job.entry.trigger_cancel(&job.slot);
            TurnPhase::Faulted(reason)
        }
        result = prompt_future => TurnPhase::Finished(prompt_result(result)),
    }
}

async fn flush_turn_updates(
    job: &PromptJob,
    cancelled: bool,
    before: &TurnStart,
    answered_turn: Option<&str>,
) {
    // Queued tool actions are applied first, so a turn end that arrived in time is counted before the sweep decides.
    job.entry.hooks.settle_tool_actions().await;
    let reason = if cancelled {
        "Cancelled"
    } else {
        "Not completed"
    };
    if let Some(prompt_id) = answered_turn {
        job.entry
            .tools
            .close_answered_prompt(prompt_id, reason)
            .await;
    } else if job.entry.tools.turn_ends() == before.turn_ends {
        // A turn that saw no turn-end hook closes all its open calls here.
        job.entry.tools.sweep_except(&before.others, reason).await;
    }
    job.entry.tools.clear_cancel();
    if let Err(error) = job.entry.tools.flush().await {
        tracing::warn!(%error, "tool updates could not be flushed at turn end");
    }
    if let Err(error) = job.entry.updates.flush().await {
        tracing::warn!(%error, "session updates could not be flushed at turn end");
    }
}

fn turn_result(
    phase: TurnPhase,
    stopped_by_client: bool,
    session_id: &str,
    updates_lost: bool,
) -> Result<TurnOutcome, AcpError> {
    if stopped_by_client {
        return Ok(TurnOutcome::cancelled());
    }
    match phase {
        TurnPhase::Finished(Ok(outcome)) => Ok(outcome),
        TurnPhase::Finished(Err(err)) if err.kind == DriverErrorKind::Cancelled => {
            Ok(TurnOutcome::cancelled())
        }
        TurnPhase::Finished(Err(err)) => {
            Err(from_driver_error_naming(&err, session_id, updates_lost))
        }
        TurnPhase::Faulted(reason) => Err(hook_fault(&reason, session_id)),
        TurnPhase::Cancelled => Ok(TurnOutcome::cancelled()),
    }
}

fn encode_prompt_outcome(outcome: TurnOutcome) -> Result<Value, AcpError> {
    let response = PromptResponse::new(outcome.stop_reason);
    let response = match outcome.meta {
        Some(meta) => response.meta(meta),
        None => response,
    };
    serde_json::to_value(response).map_err(AcpError::into_internal_error)
}
