use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::RequestCancellation;
use agent_client_protocol::v1::{Responder, schema::PromptResponse};
use agent_client_protocol::{Error as AcpError, v1::schema::ContentBlock};
use serde_json::Value;
use tokio::sync::watch;

use crate::acp::driver::{DriverError, DriverErrorKind, TurnOutcome};
use crate::acp::error::from_driver_error;
use crate::acp::router::AcpServerConfig;
use crate::acp::session_entry::{SessionEntry, TurnControl};

pub(crate) struct PromptJob {
    pub entry: Arc<SessionEntry>,
    pub slot: Arc<TurnControl>,
    pub cancel_rx: watch::Receiver<bool>,
    pub cancellation: RequestCancellation,
    pub blocks: Vec<ContentBlock>,
}

enum TurnPhase {
    Finished(Result<TurnOutcome, DriverError>),
    Cancelled,
}

async fn wait_cancel_flag(cancel_rx: &mut watch::Receiver<bool>) {
    while !*cancel_rx.borrow() {
        if cancel_rx.changed().await.is_err() {
            break;
        }
    }
}

pub(crate) fn spawn_prompt(job: PromptJob, responder: Responder<Value>, config: AcpServerConfig) {
    tokio::spawn(async move {
        let response = run_turn(&job, &config).await;
        job.entry.finish_turn(&job.slot);
        if let Err(error) = responder.respond_with_result(response) {
            tracing::debug!(%error, "turn response not sent; the client connection closed");
        }
    });
}

async fn run_turn(job: &PromptJob, config: &AcpServerConfig) -> Result<Value, AcpError> {
    let mut cancel_rx = job.cancel_rx.clone();
    let phase = run_driver_phase(job, config, &mut cancel_rx).await;
    let client_cancelled = match &phase {
        TurnPhase::Cancelled => true,
        TurnPhase::Finished(_) => job.entry.is_closed(),
    };

    flush_turn_updates(job, config, client_cancelled).await;
    turn_result(phase, client_cancelled, &job.entry.session_id.0).and_then(encode_prompt_outcome)
}

/// Runs the driver prompt; a driver that ignores cancel past the fallback has its session closed.
async fn run_driver_phase(
    job: &PromptJob,
    config: &AcpServerConfig,
    cancel_rx: &mut watch::Receiver<bool>,
) -> TurnPhase {
    let session = job.entry.driver_session.clone();
    let Some(prompt) = job
        .slot
        .start_driver_prompt(|| session.prompt(job.blocks.clone()))
    else {
        return TurnPhase::Cancelled;
    };
    let mut prompt = Box::pin(prompt);

    let phase = select_turn_phase(job, cancel_rx, &mut prompt).await;
    let healthy = if matches!(phase, TurnPhase::Cancelled) {
        // The prompt keeps being polled while cancel is delivered, since a driver may need it to accept cancel.
        let (cancel_settled, prompt_ended) = tokio::join!(
            settle_driver_cancel(job, config.cancel_fallback),
            tokio::time::timeout(config.cancel_fallback, &mut prompt),
        );
        cancel_settled && prompt_ended.is_ok()
    } else {
        settle_driver_cancel(job, config.cancel_fallback).await
    };
    if !healthy {
        tracing::warn!("driver ignored cancel past the fallback; closing its session");
        job.entry.close_wedged(config.cancel_fallback).await;
    }
    phase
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

async fn select_turn_phase<F>(
    job: &PromptJob,
    cancel_rx: &mut watch::Receiver<bool>,
    prompt_future: &mut F,
) -> TurnPhase
where
    F: Future<Output = Result<TurnOutcome, DriverError>> + Unpin,
{
    tokio::select! {
        biased;
        _ = wait_cancel_flag(cancel_rx) => {
            job.entry.trigger_cancel(&job.slot);
            TurnPhase::Cancelled
        }
        _ = job.cancellation.cancelled() => {
            job.entry.trigger_cancel(&job.slot);
            TurnPhase::Cancelled
        }
        result = prompt_future => TurnPhase::Finished(result),
    }
}

async fn flush_turn_updates(job: &PromptJob, config: &AcpServerConfig, cancelled: bool) {
    if !config.turn_end_grace.is_zero() {
        tokio::time::sleep(config.turn_end_grace).await;
    }
    let reason = if cancelled {
        "Cancelled"
    } else {
        "Not completed"
    };
    job.entry.tools.sweep_open(reason).await;
    if let Err(error) = job.entry.tools.flush().await {
        tracing::warn!(%error, "tool updates could not be flushed at turn end");
    }
    if let Err(error) = job.entry.updates.flush().await {
        tracing::warn!(%error, "session updates could not be flushed at turn end");
    }
}

fn turn_result(
    phase: TurnPhase,
    client_cancelled: bool,
    session_id: &str,
) -> Result<TurnOutcome, AcpError> {
    if client_cancelled {
        return Ok(TurnOutcome::cancelled());
    }
    match phase {
        TurnPhase::Finished(Ok(outcome)) => Ok(outcome),
        TurnPhase::Finished(Err(err)) if err.kind == DriverErrorKind::Cancelled => {
            Ok(TurnOutcome::cancelled())
        }
        TurnPhase::Finished(Err(err)) => Err(from_driver_error(&err, session_id)),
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
