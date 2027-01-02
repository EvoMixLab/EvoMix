//! Closing a session: stop its turn, send its last updates within the close window, stop the queue, then close the driver.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::acp::session_entry::{PROMPT_STOP_WAIT, SessionEntry, lock};

/// What an awaited close did not finish. A failed driver close keeps the session's identifier held, and updates that
/// the client did not take within the close window are reported as lost.
#[derive(Debug)]
pub(crate) struct CloseFailure {
    pub(crate) driver: Option<DriverError>,
    pub(crate) updates_lost: bool,
}

impl CloseFailure {
    fn outcome(driver: Result<(), DriverError>, updates_lost: bool) -> Result<(), Self> {
        match driver {
            Ok(()) if !updates_lost => Ok(()),
            driver => Err(Self {
                driver: driver.err(),
                updates_lost,
            }),
        }
    }
}

impl SessionEntry {
    /// Stops the running turn and the work that Claude Code started itself, and waits at most `PROMPT_STOP_WAIT` for both to end.
    async fn stop_turn(&self) {
        self.mark_closed();
        // The hooks stay open until teardown, so the stop hook still reaches the turn; no new question is asked meanwhile.
        self.hooks.refuse_permissions();
        self.cancel_turn();
        // Claude Code that has ended runs no work of its own, so there is nothing left to stop or to wait for.
        if !self.is_ended() {
            self.cancel_own_work();
        }
        let stopped = async {
            self.wait_turn_answered().await;
            // Claude Code may have ended while the turn was answering, and then it has no work left to wait for.
            if !self.is_ended() {
                self.own_work.wait_ended().await;
            }
        };
        let _ = tokio::time::timeout(PROMPT_STOP_WAIT, stopped).await;
    }

    /// Waits until no turn is registered, which happens once the prompt answer is queued.
    async fn wait_turn_answered(&self) {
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

    /// Closes a session that no client awaits. The failure or the lost updates are sent to the client in a task that
    /// the connection tracks, and a connection that ends waits for it.
    ///
    /// A failed driver close is kept for the next close to report, unless the notice has already named it.
    pub async fn close_unawaited(&self, close_deadline: Duration) {
        self.mark_closed();
        if !self.claim_driver_close() {
            self.wait_driver_close_finished().await;
            return;
        }
        // Dropped after the notice and the failure are settled, so a waiter that wakes finds both.
        let _finished = DriverCloseFinished(&self.close_finished);
        self.stop_turn().await;
        self.close_queue().await;
        self.teardown();
        match self.run_driver_close(close_deadline).await {
            Ok(()) => self.loss.end_unawaited(None),
            Err(error) => {
                tracing::warn!(%error, "driver close failed");
                self.loss.end_unawaited(Some(&error));
                *lock(&self.close_failure) = Some(error);
            }
        }
    }

    /// Ends a session whose turn is the caller and has been stopped, because its driver ignored cancel. That turn stays
    /// registered until it answers, so nothing here waits for it: the driver closes now, and the queue closes once the
    /// turn has answered or `PROMPT_STOP_WAIT` has passed. A close that another caller has started is left to that caller.
    pub(crate) async fn close_stopped_turn(self: &Arc<Self>, close_deadline: Duration) {
        self.mark_closed();
        self.hooks.close();
        self.loss.start_window();
        if !self.claim_driver_close() {
            return;
        }
        if let Err(error) = self.run_driver_close(close_deadline).await {
            tracing::warn!(%error, "driver close failed");
            *lock(&self.close_failure) = Some(error);
        }
        let entry = self.clone();
        self.end
            .runtime()
            .spawn(async move { entry.finish_stopped_turn().await });
    }

    /// Runs once the stopped turn has answered, or `PROMPT_STOP_WAIT` has passed: its last updates go out within the window,
    /// the queue stops, and a close that no client asked for reports what was lost. Only then is the driver's close finished
    /// for its waiters. The wait is bounded because a client that reads nothing can hold the turn's answer back for good.
    async fn finish_stopped_turn(&self) {
        let _finished = DriverCloseFinished(&self.close_finished);
        let _ = tokio::time::timeout(PROMPT_STOP_WAIT, self.wait_turn_answered()).await;
        self.close_queue().await;
        let failure = lock(&self.close_failure);
        self.loss.end_unawaited(failure.as_ref());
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

    /// Opens the close window, sends the last updates within it, then stops the forwarder and drops the tables.
    ///
    /// A client that does not read loses what it has not taken when the window ends, and the loss is counted when the
    /// forwarder stops. The window is the only wait here: the driver's close comes after it.
    async fn close_queue(&self) {
        self.loss.start_window();
        if self.forwarder_running() {
            match self.loss.within_window(self.sweep_and_flush()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, "the last updates of the closed session could not be sent");
                }
                Err(_elapsed) => self.loss.flush_timed_out(),
            }
        }
        self.stop_queue().await;
        self.tools.release();
    }

    /// Stops the forwarder and waits until it has ended, so that every update it still held is counted as lost.
    pub(crate) async fn stop_queue(&self) {
        let task = lock(&self.forwarder_task).take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
        self.loss.stopped();
    }

    /// Whether the forwarder still passes updates on; once it is stopped, the updates still queued are dropped.
    fn forwarder_running(&self) -> bool {
        lock(&self.forwarder_task).is_some()
    }

    /// Stops the hooks and forgets the turn, once the queue has stopped and before the driver closes.
    fn teardown(&self) {
        self.hooks.close();
        *lock(&self.turn) = None;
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

    /// Fails the calls that are still open, so every call on the wire has a final status before the session goes,
    /// then sends every queued update to the connection.
    async fn sweep_and_flush(&self) -> Result<(), DriverError> {
        self.tools.sweep_open("Not completed").await;
        self.tools.flush().await?;
        self.updates.flush().await
    }

    /// Stops the task that passes updates to the connection, without counting what it held.
    fn stop_forwarder(&self) {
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

/// Closes one session's driver runtime once, bounded by `close_deadline`, and answers the close that asked for it.
/// A repeated close waits for that close, then reports a failure that nobody has reported yet.
pub(crate) async fn close_driver_entry(
    entry: &Arc<SessionEntry>,
    close_deadline: Duration,
) -> Result<(), CloseFailure> {
    if !entry.claim_driver_close() {
        entry.wait_driver_close_finished().await;
        return CloseFailure::outcome(entry.take_close_failure(), entry.loss.close_answer());
    }
    let _finished = DriverCloseFinished(&entry.close_finished);
    entry.stop_turn().await;
    entry.close_queue().await;
    entry.teardown();
    let driver = entry.run_driver_close(close_deadline).await;
    CloseFailure::outcome(driver, entry.loss.close_answer())
}
