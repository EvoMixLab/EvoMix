use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionId;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::acp::agent_end::EndState;
use crate::acp::driver::{DriverError, DriverSession};
use crate::acp::error::AGENT_ENDED;
use crate::acp::fault_notice::{FaultNotice, send_notice};
use crate::acp::hooks::HookReceiver;
use crate::acp::outgoing::{CLOSE_UPDATE_WAIT, Notice, OwnWorkState, UpdateLoss, UpdateSender};
use crate::acp::tools::ToolHandle;
use crate::acp::turn_control::{DriverPrompt, TurnControl};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long a close waits for the running prompt to be answered, and for the work that Claude
/// Code started itself to end, before it closes the driver anyway.
pub(crate) const PROMPT_STOP_WAIT: Duration = Duration::from_secs(5);

pub(crate) struct SessionEntry {
    pub session_id: SessionId,
    pub hooks: HookReceiver,
    pub tools: ToolHandle,
    pub updates: UpdateSender,
    /// Counts the updates that the client has not taken, and holds the window for them once the session is over.
    pub loss: Arc<UpdateLoss>,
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
    /// Turns to `true` when the session takes prompts: at once, or after a load has sent its history and answer.
    pub ready: watch::Sender<bool>,
    /// Counts ended turns, so a close can wait until the running prompt has its answer.
    pub turn_ended: watch::Sender<u64>,
    /// Counts the client's cancels of this session, so a prompt that waits for a load can see one.
    pub client_cancels: watch::Sender<u64>,
    /// Held by the one prompt that waits for a load to take prompts; a prompt that comes meanwhile is refused, not queued.
    pub waiting_prompt: AtomicBool,
}

impl SessionEntry {
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Marks the session closed and ends its fault watcher.
    pub(crate) fn mark_closed(&self) {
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

    /// Whether the session takes prompts yet; a load takes them once its history and answer are out.
    pub fn is_ready(&self) -> bool {
        *self.ready.borrow()
    }

    /// Whether a prompt waits for a load to take prompts.
    pub(crate) fn prompt_waiting(&self) -> bool {
        self.waiting_prompt.load(Ordering::SeqCst)
    }

    /// Claims the waiting slot of a load; `false` when a prompt already holds it.
    pub(crate) fn claim_waiting_prompt(&self) -> bool {
        self.waiting_prompt
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    pub(crate) fn release_waiting_prompt(&self) {
        self.waiting_prompt.store(false, Ordering::SeqCst);
    }

    /// Waits until the session takes prompts, or until it closes while a load still sends its history.
    pub(crate) async fn wait_ready(&self) {
        let mut ready = self.ready.subscribe();
        let mut closing = self.closing.subscribe();
        loop {
            if *ready.borrow() || *closing.borrow() {
                return;
            }
            tokio::select! {
                _ = ready.changed() => {}
                _ = closing.changed() => {}
            }
        }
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
        self.finish_turn_holding(&mut guard, slot);
    }

    /// Ends the turn while the caller holds the turn lock; clears the slot, the hooks' turn state and wakes waiters.
    pub(crate) fn finish_turn_holding(
        self: &Arc<Self>,
        turn: &mut Option<Arc<TurnControl>>,
        slot: &Arc<TurnControl>,
    ) {
        if turn
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, slot))
        {
            *turn = None;
            // Under the turn lock, so the next turn cannot start before the cancel state is cleared.
            self.hooks.end_turn();
            self.turn_ended
                .send_modify(|count| *count = count.wrapping_add(1));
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
        // Synchronously, so the window opens at the moment Claude Code has ended, not when the task below runs.
        self.loss.start_window();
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
        self.client_cancels
            .send_modify(|count| *count = count.wrapping_add(1));
        let turn = lock(&self.turn);
        if let Some(slot) = turn.as_ref() {
            slot.stopped_by_client.store(true, Ordering::SeqCst);
            self.trigger_cancel(slot);
        } else {
            self.cancel_own_work();
        }
    }

    /// Watches the client's cancels, so a prompt waiting for a load answers a cancel that comes after it.
    pub(crate) fn client_cancel_watch(&self) -> watch::Receiver<u64> {
        self.client_cancels.subscribe()
    }

    /// Stops the running turn without counting it as the client's stop, so its own error still reaches the answer.
    pub fn cancel_turn(&self) {
        let turn = lock(&self.turn);
        if let Some(slot) = turn.as_ref() {
            self.trigger_cancel(slot);
        }
    }

    /// Asks the driver to stop the work that Claude Code started itself, once for each run of it.
    pub(crate) fn cancel_own_work(&self) {
        if self.own_work.take_cancel() {
            self.spawn_own_work_cancel();
        }
    }

    /// Asks the driver to stop the work that Claude Code started itself, on a task of its own.
    fn spawn_own_work_cancel(&self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let session = self.driver_session.clone();
        let handle = runtime.spawn(async move {
            if let Err(error) = session.cancel().await {
                tracing::warn!(%error, "driver did not accept cancel of its own work");
            }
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

    /// Ends the session because its driver ignored a cancel, and returns whether this has told the client of the end.
    ///
    /// `detail` is the driver's own end when its answer named one, so the notice does not blame the cancel.
    /// It does not say the end when the driver has reported an end and then ended its prompt, because that says it.
    pub(crate) async fn end_after_ignored_cancel(
        self: &Arc<Self>,
        prompt_ended: bool,
        detail: &str,
    ) -> bool {
        let is_first_end = self.end.record(detail.to_owned());
        let says_end = is_first_end || !prompt_ended;
        let notice = async {
            if says_end && let Some(detail) = self.end.detail() {
                self.say_agent_end(&detail).await;
            }
        };
        // At the same time, because the notice waits for a client that reads nothing, and the driver must not run on.
        tokio::join!(notice, self.close_stopped_turn(self.end.close_deadline()));
        says_end
    }

    /// Tells a client that asked that Claude Code has ended, after the updates that came before it, and returns once the
    /// notice has gone out. The notice does not wait in the queue, because the window for the updates could drop it.
    pub(crate) async fn say_agent_end(&self, detail: &str) {
        // Opened here as well: a flush that starts before the window opens is not bounded by it.
        self.loss.start_window();
        if let Err(error) = self.updates.flush().await {
            tracing::warn!(%error, "the updates before agent_ended were not all sent");
            // Nothing still queued may come after the notice, so the queue stops and counts what it holds as lost.
            self.stop_queue().await;
        }
        self.loss
            .tell_now(Notice::Problem {
                kind: AGENT_ENDED.to_owned(),
                detail: detail.to_owned(),
            })
            .await;
    }

    /// Waits until the end of the session has settled: its driver's close, or the window for its last updates, whichever
    /// comes first. Then it tells whether an update was lost, so the answer that says Claude Code has ended can name it.
    pub(crate) async fn end_settled(&self) -> bool {
        let bound = self.end.close_deadline() + CLOSE_UPDATE_WAIT;
        let _ = tokio::time::timeout(bound, self.wait_driver_close_finished()).await;
        self.loss.lost_by_now()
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
