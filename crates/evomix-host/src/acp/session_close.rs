//! Closing a session: stop its turn and wait for its answer, fail open calls, then close the driver.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::acp::session_entry::{PROMPT_STOP_WAIT, SessionEntry, lock};

/// How long a close waits for the last updates of the session to reach the client.
const CLOSE_UPDATE_WAIT: Duration = Duration::from_secs(5);

impl SessionEntry {
    /// Marks the session closed, stops its running turn and waits for its prompt to be answered, at most 5 s.
    pub(crate) async fn close_turn(&self) {
        self.mark_closed();
        self.cancel_turn();
        let _ = tokio::time::timeout(PROMPT_STOP_WAIT, self.wait_turn_answered()).await;
    }

    /// Waits until no turn is registered, which happens once the prompt answer is queued.
    pub(crate) async fn wait_turn_answered(&self) {
        let mut ended = self.turn_ended.subscribe();
        loop {
            if self.active_turn().is_none() {
                return;
            }
            if ended.changed().await.is_err() {
                return;
            }
        }
    }

    /// Closes a session that no client awaits, keeping a failure for the next close to report.
    ///
    /// The forwarder goes on while a turn runs, because a turn whose driver ignored the cancel still sends its last
    /// updates; it stops once no turn is left.
    pub async fn close_unawaited(&self, close_deadline: Duration) {
        self.mark_closed();
        self.hooks.close();
        if !self.claim_driver_close() {
            self.wait_driver_close_finished().await;
        } else {
            // Dropped after the failure is stored, so a waiter that wakes finds it.
            let _finished = DriverCloseFinished(&self.close_finished);
            if let Err(error) = self.run_driver_close(close_deadline).await {
                tracing::warn!(%error, "driver close failed");
                *lock(&self.close_failure) = Some(error);
            }
        }
        if self.active_turn().is_none() {
            self.finish_closed_session().await;
        }
    }

    /// Fails the calls that are still open and stops the forwarder, once no close call is left to do it.
    pub(crate) async fn finish_closed_session(&self) {
        self.close_remaining_calls().await;
        self.stop_forwarder();
    }

    /// Whether this caller is the first to start the driver's close, and so must run it.
    fn claim_driver_close(&self) -> bool {
        !self.close_started.swap(true, Ordering::SeqCst)
    }

    /// Waits until the driver's close, which another caller started, has ended.
    pub(crate) async fn wait_driver_close_finished(&self) {
        let mut finished = self.close_finished.subscribe();
        let _ = finished.wait_for(|done| *done).await;
    }

    /// Takes the failure of a close that no client awaited, so exactly one later close reports it.
    fn take_close_failure(&self) -> Result<(), DriverError> {
        let failure = lock(&self.close_failure).take();
        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Runs the driver's close for the caller that claimed it, bounded by `close_deadline`.
    /// A panic of the driver becomes a failed close instead of leaving the close unanswered.
    async fn run_driver_close(&self, close_deadline: Duration) -> Result<(), DriverError> {
        let session = self.driver_session.clone();
        let mut task = tokio::spawn(async move { session.close().await });
        let result = match tokio::time::timeout(close_deadline, &mut task).await {
            Ok(Ok(result)) => result,
            Ok(Err(error)) if error.is_panic() => Err(DriverError::general(
                "the driver panicked while closing the session",
            )),
            Ok(Err(error)) => Err(DriverError::general(format!(
                "the driver's close task ended before it answered: {error}"
            ))),
            Err(_elapsed) => {
                task.abort();
                Err(DriverError::general(format!(
                    "the driver did not answer the close within {} seconds, so EvoMix stopped waiting for it",
                    close_deadline.as_secs_f64()
                )))
            }
        };
        if result.is_ok() {
            self.close_ok.store(true, Ordering::SeqCst);
        }
        result
    }

    /// Fails the calls that are still open, so every call on the wire has a final status before the session goes.
    ///
    /// A client that does not read must not hold the close: the sweep and the flush together are bounded.
    async fn close_remaining_calls(&self) {
        if lock(&self.forwarder_task).is_none() {
            return;
        }
        let finished = async {
            self.tools.sweep_open("Not completed").await;
            self.tools.flush().await?;
            self.updates.flush().await
        };
        match tokio::time::timeout(CLOSE_UPDATE_WAIT, finished).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(%error, "the last updates of the closed session could not be sent");
            }
            Err(_) => {
                tracing::warn!("the client did not take the last updates of the closed session")
            }
        }
    }

    /// Stops the task that passes updates to the connection.
    pub(crate) fn stop_forwarder(&self) {
        if let Some(task) = lock(&self.forwarder_task).take() {
            task.abort();
        }
    }

    /// Idempotent synchronous teardown of hooks, forwarder and turn cancellation.
    pub fn close_sync(&self) {
        self.mark_closed();
        self.cancel_turn();
        self.hooks.close();
        self.stop_forwarder();
        *lock(&self.turn) = None;
    }
}

/// Marks the driver's close as finished when dropped, so a close that is cancelled still wakes its waiters.
struct DriverCloseFinished<'entry>(&'entry watch::Sender<bool>);

impl Drop for DriverCloseFinished<'_> {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

/// Closes one session's driver runtime once, bounded by `close_deadline`; a repeated close waits for that close and reports a failure nobody has reported.
pub(crate) async fn close_driver_entry(
    entry: &Arc<SessionEntry>,
    close_deadline: Duration,
) -> Result<(), DriverError> {
    if !entry.claim_driver_close() {
        // Another caller closes the driver: stop the turn as this close would, and wait for its answer and that close.
        entry.close_turn().await;
        entry.close_remaining_calls().await;
        entry.close_sync();
        entry.wait_driver_close_finished().await;
        return entry.take_close_failure();
    }
    let _finished = DriverCloseFinished(&entry.close_finished);
    entry.close_turn().await;
    entry.close_remaining_calls().await;
    entry.close_sync();
    entry.run_driver_close(close_deadline).await
}

/// For a close that no client awaits, so a failure can only be logged.
pub(crate) async fn close_and_log(entry: &Arc<SessionEntry>, close_deadline: Duration) {
    if let Err(error) = close_driver_entry(entry, close_deadline).await {
        tracing::warn!(%error, "driver close failed");
    }
}
