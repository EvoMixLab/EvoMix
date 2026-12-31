//! The tasks that watch the clock for a session: answers that waited for their message, turns that
//! wait for their last row, and the terminal's `state=done` reports.

use std::sync::Arc;
use std::time::Instant;

use tokio::sync::mpsc;

use crate::claude_code::state::Shared;
use crate::claude_code::status::TurnReport;

/// Sends answers that have waited a second without a message, from the transcript.
pub(crate) async fn answer_timer(shared: Arc<Shared>) {
    let mut changed = shared.answers_watch();
    loop {
        let Some(deadline) = shared.next_answer_deadline().await else {
            if changed.changed().await.is_err() {
                break;
            }
            continue;
        };
        let sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
        tokio::select! {
            () = sleep => shared.answers_due().await,
            result = changed.changed() => {
                if result.is_err() {
                    break;
                }
            }
        }
    }
}

/// Ends a turn whose last row did not come in time.
pub(crate) async fn turn_timer(shared: Arc<Shared>) {
    let mut changed = shared.answers_watch();
    loop {
        let Some(deadline) = shared.turn_deadline().await else {
            if changed.changed().await.is_err() {
                break;
            }
            continue;
        };
        let sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
        tokio::select! {
            () = sleep => shared.turn_expired(Instant::now()).await,
            result = changed.changed() => {
                if result.is_err() {
                    break;
                }
            }
        }
    }
}

/// Feeds the terminal's `state=working` and `state=done` reports to the session.
pub(crate) async fn turn_reports(
    mut reports: mpsc::UnboundedReceiver<TurnReport>,
    shared: Arc<Shared>,
) {
    while let Some(report) = reports.recv().await {
        match report {
            TurnReport::Working => shared.on_state_working().await,
            TurnReport::Done => shared.on_state_done().await,
        }
    }
}
