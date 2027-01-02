//! The updates of one session that its client has not taken, and how the client learns of them.

use std::future::Future;
use std::sync::Mutex;

use agent_client_protocol::Client;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::SessionId;
use tokio::sync::oneshot;
use tokio::time::{Duration, Instant, error::Elapsed};

use super::{Notice, send_notification_now};
use crate::acp::capabilities::ClientNotices;
use crate::acp::driver::DriverError;
use crate::acp::error::{CLOSE_FAILED, UPDATES_LOST, close_failed_detail, updates_lost_text};
use crate::acp::outbound_budget::OutboundBudget;
use crate::acp::session_entry::lock;

/// How long the last updates of a session that is over may wait for its client to take them.
pub(crate) const CLOSE_UPDATE_WAIT: Duration = Duration::from_secs(5);

/// Where a queue reports what its client did not take: the connection, and the notices that the client asked for.
pub(crate) struct LossReport {
    pub(crate) session_id: SessionId,
    pub(crate) connection: ConnectionTo<Client>,
    pub(crate) outbound: OutboundBudget,
    pub(crate) notices: ClientNotices,
}

/// What a queue knows of the updates of one session that its client has not taken.
#[derive(Default)]
struct LossState {
    /// Updates accepted into the queue that have not reached the connection yet.
    pending: usize,
    /// Whether an update was dropped or refused, so the client is owed a word about it.
    lost: bool,
    /// Whether the client has been told of the losses, so that a later loss is not repeated.
    told: bool,
    /// Whether a close that a client asked for has answered, so its losses are named once.
    answered: bool,
    /// Whether the session is over for its client: its close has answered, or its end has been reported.
    ended: bool,
    /// Whether the session never reached its client, such as a start that was refused, so nothing is sent about it.
    silent: bool,
}

/// Counts the updates of one session that have not reached the connection, and holds the window in which the client
/// must take the rest once the session is over.
pub(crate) struct UpdateLoss {
    report: Option<LossReport>,
    state: Mutex<LossState>,
    window: Mutex<Option<Instant>>,
}

impl UpdateLoss {
    pub(crate) fn new(report: LossReport) -> Self {
        Self::with_report(Some(report))
    }

    /// For a sink that does not count its updates, so a timed-out flush is the only sign of a loss.
    #[cfg(test)]
    pub(crate) fn untracked() -> Self {
        Self::with_report(None)
    }

    fn with_report(report: Option<LossReport>) -> Self {
        Self {
            report,
            state: Mutex::new(LossState::default()),
            window: Mutex::new(None),
        }
    }

    /// Opens the window for the rest of the updates, at the moment the session is over. The first start counts.
    pub(crate) fn start_window(&self) {
        let mut window = lock(&self.window);
        if window.is_none() {
            *window = Some(Instant::now() + CLOSE_UPDATE_WAIT);
        }
    }

    fn window(&self) -> Option<Instant> {
        *lock(&self.window)
    }

    /// Waits for `future`: without a limit while the session is open, and once it is over, only until the window ends.
    pub(crate) async fn within_window<T>(
        &self,
        future: impl Future<Output = T>,
    ) -> Result<T, Elapsed> {
        match self.window() {
            Some(deadline) => tokio::time::timeout_at(deadline, future).await,
            None => Ok(future.await),
        }
    }

    /// Counts an update that is about to enter the queue.
    pub(crate) fn queued(&self) {
        lock(&self.state).pending += 1;
    }

    /// Counts an update that the forwarder has handed to the connection.
    pub(crate) fn handed_over(&self) {
        let mut state = lock(&self.state);
        state.pending = state.pending.saturating_sub(1);
    }

    /// Counts an update that was counted as queued but did not enter the queue, or was refused after it did.
    pub(crate) fn refused(&self) {
        {
            let mut state = lock(&self.state);
            state.pending = state.pending.saturating_sub(1);
        }
        self.dropped();
    }

    /// Counts an update that was dropped before it was queued, such as one whose wait for budget ended with the window.
    pub(crate) fn dropped(&self) {
        let tell_now = {
            let mut state = lock(&self.state);
            state.lost = true;
            let tell_now = state.ended && !state.told;
            state.told |= tell_now;
            tell_now
        };
        if tell_now {
            self.tell(updates_lost_notice());
        }
    }

    /// Counts the updates still queued or in flight when the queue stops: they will not reach the client.
    pub(crate) fn stopped(&self) {
        let mut state = lock(&self.state);
        if state.pending > 0 {
            state.lost = true;
        }
        state.pending = 0;
    }

    /// A flush that timed out shows a loss only for a sink that does not count its updates.
    pub(crate) fn flush_timed_out(&self) {
        if self.report.is_none() {
            lock(&self.state).lost = true;
        }
    }

    /// Whether an update is lost already, or still queued after the window has ended, so that it will not be sent.
    /// The answer that says Claude Code has ended reports this to its client.
    pub(crate) fn lost_by_now(&self) -> bool {
        let state = lock(&self.state);
        state.lost
            || (state.pending > 0
                && self
                    .window()
                    .is_some_and(|deadline| Instant::now() >= deadline))
    }

    /// Answers a close that a client asked for, and returns whether the answer must name lost updates. The losses are
    /// named once: a repeated close answers without them.
    pub(crate) fn close_answer(&self) -> bool {
        let mut state = lock(&self.state);
        state.ended = true;
        let report = state.lost && !state.answered;
        state.answered = true;
        state.told |= report;
        report
    }

    /// Ends a session that no client asked to close. A failed driver close is reported as `close_failed`, and lost
    /// updates as `updates_lost`, once. The connection tracks the notice, so that a connection that ends waits for it.
    pub(crate) fn end_unawaited(&self, driver: Option<&DriverError>) {
        let (lost, told) = {
            let mut state = lock(&self.state);
            state.ended = true;
            (state.lost, state.told)
        };
        let notice = match driver {
            Some(error) => Some(close_failed_notice(error, lost)),
            None if lost && !told => Some(updates_lost_notice()),
            None => None,
        };
        let Some(notice) = notice else {
            return;
        };
        lock(&self.state).told = true;
        self.tell(notice);
    }

    /// Marks a session that never reached its client, such as a start that was refused: nothing is sent about it.
    pub(crate) fn discard(&self) {
        let mut state = lock(&self.state);
        state.silent = true;
        state.told = true;
    }

    /// Sends a notice in a task of its own, which waits for the client to read for as long as the connection lasts.
    /// The connection tracks that task. The receiver resolves once the connection's writer has taken the notice.
    fn tell(&self, notice: Notice) -> Option<oneshot::Receiver<()>> {
        let report = self.report.as_ref()?;
        if lock(&self.state).silent || !notice.asked_for(report.notices) {
            return None;
        }
        let message = match notice.into_message(&report.session_id) {
            Ok(message) => message,
            Err(error) => {
                tracing::warn!(%error, "notice not sent");
                return None;
            }
        };
        let connection = report.connection.clone();
        let outbound = report.outbound.clone();
        let (done, taken) = oneshot::channel();
        let task = tokio::spawn(async move {
            send_notification_now(&connection, message, &outbound, || {}).await;
            let _ = done.send(());
        });
        report.outbound.track_notice(task);
        Some(taken)
    }

    /// Sends a notice outside the queue of updates, so that no window can drop it, and returns once the connection has
    /// taken it. Like an answer, it waits for the client for as long as the connection lasts.
    pub(crate) async fn tell_now(&self, notice: Notice) {
        if let Some(taken) = self.tell(notice) {
            let _ = taken.await;
        }
    }
}

fn updates_lost_notice() -> Notice {
    Notice::Problem {
        kind: UPDATES_LOST.to_owned(),
        detail: updates_lost_text(),
    }
}

fn close_failed_notice(error: &DriverError, updates_lost: bool) -> Notice {
    Notice::Problem {
        kind: CLOSE_FAILED.to_owned(),
        detail: close_failed_detail(error, updates_lost),
    }
}
