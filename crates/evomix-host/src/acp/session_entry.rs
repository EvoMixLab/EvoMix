use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionId;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::acp::agent_end::{EndState, IGNORED_CANCEL_DETAIL};
use crate::acp::driver::{DriverError, DriverSession};
use crate::acp::error::AGENT_ENDED;
use crate::acp::fault_notice::{FaultNotice, send_notice};
use crate::acp::hooks::HookReceiver;
use crate::acp::outgoing::{OwnWorkState, UpdateSender};
use crate::acp::tools::ToolHandle;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Driver-side state of a turn, under one lock so prompt start, cancel and prompt end order against each other.
#[derive(Default)]
struct DriverPrompt {
    running: bool,
    /// A cancel accepted while the prompt ran; the prompt ends only after the caller has awaited it.
    pending_cancel: Option<JoinHandle<()>>,
}

pub(crate) struct TurnControl {
    pub cancel_tx: watch::Sender<bool>,
    pub cancel_started: AtomicBool,
    /// Whether the client has cancelled the turn or closed the session. The server also cancels turns by itself.
    pub stopped_by_client: AtomicBool,
    /// Orders prompt start against cancel, so the driver only receives cancel for a prompt it was given.
    driver: Mutex<DriverPrompt>,
}

impl TurnControl {
    /// Starts the driver prompt unless cancel already arrived; the prompt is created before cancel can see it running.
    pub fn start_driver_prompt<F>(&self, start: impl FnOnce() -> F) -> Option<F> {
        let mut driver = lock(&self.driver);
        if *self.cancel_tx.borrow() {
            return None;
        }
        let prompt = start();
        driver.running = true;
        Some(prompt)
    }

    /// Ends the prompt when no cancel is in flight; otherwise returns that cancel for the caller to await first.
    pub fn finish_driver_prompt(&self) -> Option<JoinHandle<()>> {
        let mut driver = lock(&self.driver);
        if let Some(cancel) = driver.pending_cancel.take() {
            return Some(cancel);
        }
        driver.running = false;
        None
    }
}

pub(crate) struct SessionEntry {
    pub session_id: SessionId,
    pub hooks: HookReceiver,
    pub tools: ToolHandle,
    pub updates: UpdateSender,
    /// Whether work that Claude Code started itself runs, as the driver reports it.
    pub own_work: Arc<OwnWorkState>,
    /// The tasks that stop work Claude Code started itself; a prompt waits for them before it runs.
    pub own_work_cancels: Mutex<Vec<JoinHandle<()>>>,
    pub driver_session: Arc<dyn DriverSession>,
    pub forwarder_task: Mutex<Option<JoinHandle<()>>>,
    pub turn: Mutex<Option<Arc<TurnControl>>>,
    pub closed: AtomicBool,
    pub close_started: AtomicBool,
    /// Set only when the driver's close returned `Ok`; until then the driver may still run.
    pub close_ok: AtomicBool,
    /// A failed close that no client awaited, kept for the next close to report once.
    pub close_failure: Mutex<Option<DriverError>>,
    /// Turns to `true` when the driver's close ends, so a caller that finds the close already started can wait for it.
    pub close_finished: watch::Sender<bool>,
    /// Carries the session's first hook fault, which stays for the life of the session.
    pub hook_faults: watch::Receiver<Option<String>>,
    /// Shared with the driver's `AgentEnd`, so an end reported before the session is published is found when it is attached.
    pub end: Arc<EndState>,
    /// Reports the session's first hook fault once no prompt is left to say it.
    pub notice: Arc<FaultNotice>,
    /// Turns to `true` when the session closes, which ends its fault watcher.
    pub closing: watch::Sender<bool>,
}

impl SessionEntry {
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Marks the session closed and ends its fault watcher.
    fn mark_closed(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.closing.send_replace(true);
    }

    /// Whether the driver may still run; a failed close keeps the session's id held.
    pub fn driver_running(&self) -> bool {
        !self.close_ok.load(Ordering::SeqCst)
    }

    /// The first hook fault recorded for this session, if any.
    pub fn hook_fault_reason(&self) -> Option<String> {
        self.hook_faults.borrow().clone()
    }

    /// Whether the driver has reported that Claude Code has ended.
    pub fn is_ended(&self) -> bool {
        self.end.detail().is_some()
    }

    pub fn ended_detail(&self) -> Option<String> {
        self.end.detail()
    }

    pub fn close_finished(&self) -> bool {
        *self.close_finished.borrow()
    }

    pub fn start_turn(&self) -> Option<(Arc<TurnControl>, watch::Receiver<bool>)> {
        let mut guard = lock(&self.turn);
        if self.is_ended() || self.is_closed() || guard.is_some() {
            return None;
        }
        self.hooks.begin_turn();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let slot = Arc::new(TurnControl {
            cancel_tx,
            cancel_started: AtomicBool::new(false),
            stopped_by_client: AtomicBool::new(false),
            driver: Mutex::new(DriverPrompt::default()),
        });
        *guard = Some(slot.clone());
        self.notice.prompt_started();
        Some((slot, cancel_rx))
    }

    pub fn finish_turn(self: &Arc<Self>, slot: &Arc<TurnControl>) {
        let mut guard = lock(&self.turn);
        if guard
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, slot))
        {
            *guard = None;
            // Under the turn lock, so the next turn cannot start before the cancel state is cleared.
            self.hooks.end_turn();
            if self.is_ended() {
                self.start_end_close();
            }
        }
    }

    /// Reports the session's hook fault after a prompt's answer, unless the session has closed.
    pub(crate) async fn prompt_answered(&self, said_fault: bool) {
        let Some(detail) = self.notice.prompt_answered(said_fault) else {
            return;
        };
        if !self.is_closed() {
            send_notice(&self.updates, detail).await;
        }
    }

    /// Starts the driver's close unless a prompt runs; `finish_turn` starts it when that prompt ends.
    ///
    /// In a task of its own, because a driver may call this inside `prompt`, and a cancel that comes meanwhile
    /// holds the turn lock until `prompt` has returned.
    pub(crate) fn on_agent_end(self: &Arc<Self>) {
        let entry = self.clone();
        self.end.runtime().spawn(async move {
            let turn = lock(&entry.turn);
            if turn.is_none() {
                entry.start_end_close();
            }
        });
    }

    /// The close runs in a task of its own, so that no caller which is dropped can cut it off.
    fn start_end_close(self: &Arc<Self>) {
        if self.is_closed() {
            return;
        }
        let entry = self.clone();
        let deadline = self.end.close_deadline();
        self.end
            .runtime()
            .spawn(async move { entry.close_unawaited(deadline).await });
    }

    pub fn active_turn(&self) -> Option<Arc<TurnControl>> {
        lock(&self.turn).clone()
    }

    /// Sets the cancel flag; forwards `driver.cancel()` once, and only while the driver prompt runs.
    pub fn trigger_cancel(&self, slot: &Arc<TurnControl>) {
        let mut driver = lock(&slot.driver);
        slot.cancel_tx.send_replace(true);
        if slot.cancel_started.swap(true, Ordering::SeqCst) {
            return;
        }
        self.hooks.cancel_pending_permissions();
        if driver.running {
            driver.pending_cancel = self.spawn_driver_cancel();
        }
    }

    /// Spawned under the driver lock, so a prompt that ends next cannot miss the handle.
    fn spawn_driver_cancel(&self) -> Option<JoinHandle<()>> {
        // No runtime means no task for `cancel`; the driver's `Drop` must end its process group.
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let session = self.driver_session.clone();
        Some(runtime.spawn(async move {
            if let Err(error) = session.cancel().await {
                tracing::warn!(%error, "driver did not accept cancel");
            }
        }))
    }

    /// Holds the turn lock while cancelling, so a turn that ends first is not cancelled in place of the next one.
    /// Without a prompt, a cancel stops the work that Claude Code started itself, once for each run.
    pub fn cancel_if_turn_active(&self) {
        let turn = lock(&self.turn);
        if let Some(slot) = turn.as_ref() {
            slot.stopped_by_client.store(true, Ordering::SeqCst);
            self.trigger_cancel(slot);
        } else if self.own_work.take_cancel() {
            self.spawn_own_work_cancel();
        }
    }

    /// Asks the driver to stop the work that Claude Code started itself, on a task of its own.
    fn spawn_own_work_cancel(&self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        self.hooks.cancel_own_work();
        let (session, hooks) = (self.driver_session.clone(), self.hooks.clone());
        let handle = runtime.spawn(async move {
            if let Err(error) = session.cancel().await {
                tracing::warn!(%error, "driver did not accept cancel of its own work");
            }
            hooks.own_work_has_stopped();
        });
        lock(&self.own_work_cancels).push(handle);
    }

    /// Waits until the cancels of work Claude Code started itself have ended, so a cancel cannot
    /// reach the prompt that follows it; false when one is too slow.
    pub(crate) async fn settle_own_work_cancels(&self, cancel_fallback: Duration) -> bool {
        let handles: Vec<_> = std::mem::take(&mut *lock(&self.own_work_cancels));
        if handles.is_empty() {
            return true;
        }
        let all = async {
            for handle in handles {
                if let Err(error) = handle.await {
                    tracing::warn!(%error, "own work cancel task failed");
                }
            }
        };
        tokio::time::timeout(cancel_fallback, all).await.is_ok()
    }

    /// Closes a session that no client awaits, keeping a failure for the next close to report.
    ///
    /// The forwarder goes on, because a turn whose driver ignored the cancel still sends its last updates.
    pub async fn close_unawaited(&self, close_deadline: Duration) {
        self.mark_closed();
        self.hooks.close();
        if !self.claim_driver_close() {
            self.wait_driver_close_finished().await;
            return;
        }
        // Dropped after the failure is stored, so a waiter that wakes finds it.
        let _finished = DriverCloseFinished(&self.close_finished);
        if let Err(error) = self.run_driver_close(close_deadline).await {
            tracing::warn!(%error, "driver close failed");
            *lock(&self.close_failure) = Some(error);
        }
    }

    /// Ends the session because its driver ignored a cancel, and returns whether this has told the client of the end.
    ///
    /// It does not when the driver has reported an end and then ended its prompt, because that says it.
    pub(crate) async fn end_after_ignored_cancel(&self, prompt_ended: bool) -> bool {
        let is_first_end = self.end.record(IGNORED_CANCEL_DETAIL.to_owned());
        let says_end = is_first_end || !prompt_ended;
        let notice = async {
            if says_end && let Some(detail) = self.end.detail() {
                self.say_agent_end(&detail).await;
            }
        };
        // At the same time, because the notice waits for a client that reads nothing, and the driver must not run on.
        tokio::join!(notice, self.close_unawaited(self.end.close_deadline()));
        says_end
    }

    /// Tells a client that asked that Claude Code has ended, and returns once the notice has gone out.
    pub(crate) async fn say_agent_end(&self, detail: &str) {
        let said = async {
            self.updates.problem(AGENT_ENDED, detail).await?;
            // An answer does not wait for the queue of updates, so it could overtake the notice.
            self.updates.flush().await
        };
        if let Err(error) = said.await {
            tracing::warn!(%error, "agent_ended notice not sent");
        }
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
    async fn run_driver_close(&self, close_deadline: Duration) -> Result<(), DriverError> {
        let result = match tokio::time::timeout(close_deadline, self.driver_session.close()).await {
            Ok(result) => result,
            Err(_elapsed) => Err(DriverError::general(format!(
                "the driver did not answer the close within {} seconds, so EvoMix stopped waiting for it",
                close_deadline.as_secs_f64()
            ))),
        };
        if result.is_ok() {
            self.close_ok.store(true, Ordering::SeqCst);
        }
        result
    }

    /// Idempotent synchronous teardown of hooks, forwarder and turn cancellation.
    pub fn close_sync(&self) {
        self.mark_closed();
        if let Some(slot) = self.active_turn() {
            slot.stopped_by_client.store(true, Ordering::SeqCst);
            self.trigger_cancel(&slot);
        }
        self.hooks.close();
        if let Some(task) = lock(&self.forwarder_task).take() {
            task.abort();
        }
        *lock(&self.turn) = None;
    }
}

impl Drop for SessionEntry {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        self.hooks.close();
        // Aborts the forwarder even when a panic poisoned its lock.
        let slot = self
            .forwarder_task
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(task) = slot.take() {
            task.abort();
        }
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
        // The server closes the session of a driver that ignores a cancel, and that turn still waits for its answer.
        entry.cancel_if_turn_active();
        entry.wait_driver_close_finished().await;
        return entry.take_close_failure();
    }
    entry.close_sync();
    let _finished = DriverCloseFinished(&entry.close_finished);
    entry.run_driver_close(close_deadline).await
}

/// For a close that no client awaits, so a failure can only be logged.
pub(crate) async fn close_and_log(entry: &Arc<SessionEntry>, close_deadline: Duration) {
    if let Err(error) = close_driver_entry(entry, close_deadline).await {
        tracing::warn!(%error, "driver close failed");
    }
}
