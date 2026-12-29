use std::future::Future;
use std::sync::Arc;

use agent_client_protocol::RequestCancellation;
use agent_client_protocol::v1::{Responder, schema::PromptResponse};
use agent_client_protocol::{Error as AcpError, v1::schema::ContentBlock};
use serde_json::Value;
use tokio::sync::watch;

use crate::acp::driver::{DriverError, DriverErrorKind, TurnOutcome};
use crate::acp::error::from_driver_error;
use crate::acp::router::AcpServerConfig;
use crate::acp::session::{SessionEntry, TurnControl};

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
        let _ = responder.respond_with_result(response);
    });
}

async fn run_turn(job: &PromptJob, config: &AcpServerConfig) -> Result<Value, AcpError> {
    let session = job.entry.driver_session.clone();
    let mut prompt_future = Box::pin(session.prompt(job.blocks.clone()));
    let mut cancel_rx = job.cancel_rx.clone();

    let phase = select_turn_phase(job, &mut cancel_rx, &mut prompt_future).await;
    let client_cancelled = match &phase {
        TurnPhase::Cancelled => {
            let _ = tokio::time::timeout(config.cancel_fallback, &mut prompt_future).await;
            true
        }
        TurnPhase::Finished(_) => job.entry.is_closed(),
    };

    flush_turn_updates(job, config, client_cancelled).await;
    let result = turn_result(phase, client_cancelled, &job.entry.session_id.0);
    match result {
        Ok(outcome) => encode_prompt_outcome(outcome),
        Err(acp_error) => Err(acp_error),
    }
}

async fn select_turn_phase<F>(
    job: &PromptJob,
    cancel_rx: &mut watch::Receiver<bool>,
    prompt_future: &mut F,
) -> TurnPhase
where
    F: Future<Output = Result<TurnOutcome, DriverError>> + Unpin,
{
    if *cancel_rx.borrow() {
        job.entry.trigger_cancel(&job.slot);
        return TurnPhase::Cancelled;
    }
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
    let _ = job.entry.tools.flush().await;
    let _ = job.entry.updates.flush().await;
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
