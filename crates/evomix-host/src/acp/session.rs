use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::SessionId;
use agent_client_protocol::{Client, Error as AcpError};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

use crate::acp::driver::{Driver, DriverSession};
use crate::acp::hooks::HookReceiver;
use crate::acp::outgoing::UpdateSender;
use crate::acp::permission_channel::AcpPermissionChannel;
use crate::acp::permissions::PermissionChannel;
use crate::acp::router::AcpServerConfig;
use crate::acp::tools::ToolHandle;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct TurnControl {
    pub cancel_tx: watch::Sender<bool>,
    pub cancel_started: AtomicBool,
}

pub(crate) struct SessionEntry {
    pub session_id: SessionId,
    pub hooks: HookReceiver,
    pub tools: ToolHandle,
    pub updates: UpdateSender,
    pub driver_session: Arc<dyn DriverSession>,
    pub forwarder_task: Mutex<Option<JoinHandle<()>>>,
    pub turn: Mutex<Option<Arc<TurnControl>>>,
    pub closed: AtomicBool,
    pub close_started: AtomicBool,
}

impl SessionEntry {
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn start_turn(&self) -> Option<(Arc<TurnControl>, watch::Receiver<bool>)> {
        let mut guard = lock(&self.turn);
        if self.is_closed() || guard.is_some() {
            return None;
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let slot = Arc::new(TurnControl {
            cancel_tx,
            cancel_started: AtomicBool::new(false),
        });
        *guard = Some(slot.clone());
        Some((slot, cancel_rx))
    }

    pub fn finish_turn(&self, slot: &Arc<TurnControl>) {
        let mut guard = lock(&self.turn);
        if guard
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, slot))
        {
            *guard = None;
        }
    }

    pub fn active_turn(&self) -> Option<Arc<TurnControl>> {
        lock(&self.turn).clone()
    }

    /// Triggers cancel for one turn at most once per turn: settles permissions and calls `driver.cancel()`.
    pub fn trigger_cancel(&self, slot: &Arc<TurnControl>) {
        slot.cancel_tx.send_replace(true);
        if !slot.cancel_started.swap(true, Ordering::SeqCst) {
            self.hooks.cancel_pending_permissions();
            // No runtime means no task for `cancel`; the driver's `Drop` must end its process group.
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let session = self.driver_session.clone();
                runtime.spawn(async move {
                    let _ = session.cancel().await;
                });
            }
        }
    }

    /// Cancels only when a turn is active (never sends Esc to an idle session).
    pub fn cancel_if_turn_active(&self) {
        if self.is_closed() {
            return;
        }
        if let Some(slot) = self.active_turn() {
            self.trigger_cancel(&slot);
        }
    }

    /// Idempotent synchronous teardown of hooks, forwarder and turn cancellation.
    pub fn close_sync(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Some(slot) = self.active_turn() {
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
        if let Ok(slot) = self.forwarder_task.get_mut()
            && let Some(task) = slot.take()
        {
            task.abort();
        }
    }
}

/// Closes one session's driver runtime once, bounded by `cancel_fallback`.
pub(crate) async fn close_driver_entry(entry: &Arc<SessionEntry>, cancel_fallback: Duration) {
    entry.close_sync();
    if !entry.close_started.swap(true, Ordering::SeqCst) {
        let _ = tokio::time::timeout(cancel_fallback, entry.driver_session.close()).await;
    }
}

pub(crate) struct ConnectionState {
    pub driver: Arc<dyn Driver>,
    pub config: AcpServerConfig,
    pub initialized: AtomicBool,
    pub closed: AtomicBool,
    pub sessions: Mutex<HashMap<String, Arc<SessionEntry>>>,
    connection: OnceLock<ConnectionTo<Client>>,
    permission_channel: OnceLock<Arc<dyn PermissionChannel>>,
}

impl ConnectionState {
    pub fn new(driver: Arc<dyn Driver>, config: AcpServerConfig) -> Self {
        Self {
            driver,
            config,
            initialized: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            sessions: Mutex::new(HashMap::new()),
            connection: OnceLock::new(),
            permission_channel: OnceLock::new(),
        }
    }

    pub fn ensure_connection(&self, cx: &ConnectionTo<Client>) {
        let _ = self.connection.set(cx.clone());
    }

    pub fn permission_channel(&self) -> Result<Arc<dyn PermissionChannel>, AcpError> {
        if let Some(existing) = self.permission_channel.get() {
            return Ok(existing.clone());
        }
        let connection = self
            .connection
            .get()
            .cloned()
            .ok_or_else(AcpError::internal_error)?;
        let created: Arc<dyn PermissionChannel> = Arc::new(AcpPermissionChannel::new(connection));
        let _ = self.permission_channel.set(created);
        self.permission_channel
            .get()
            .cloned()
            .ok_or_else(AcpError::internal_error)
    }

    pub fn get_session(&self, session_id: &str) -> Option<Arc<SessionEntry>> {
        lock(&self.sessions).get(session_id).cloned()
    }

    pub fn register_session(&self, entry: Arc<SessionEntry>) -> Option<Arc<SessionEntry>> {
        lock(&self.sessions).insert(entry.session_id.0.to_string(), entry)
    }

    pub async fn close_session(&self, session_id: &str) {
        let removed = lock(&self.sessions).remove(session_id);
        if let Some(entry) = removed {
            close_driver_entry(&entry, self.config.cancel_fallback).await;
        }
    }

    pub fn cancel_session(&self, session_id: &str) {
        if let Some(entry) = self.get_session(session_id) {
            entry.cancel_if_turn_active();
        }
    }

    /// Synchronously closes every session's hooks, forwarders and turn cancels; spawns bounded driver closes.
    pub fn shutdown_sync(&self) {
        let drained = self.drain_and_close_sync();
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        for entry in drained {
            let fallback = self.config.cancel_fallback;
            tokio::spawn(async move { close_driver_entry(&entry, fallback).await });
        }
    }

    fn drain_and_close_sync(&self) -> Vec<Arc<SessionEntry>> {
        self.closed.store(true, Ordering::SeqCst);
        let drained: Vec<Arc<SessionEntry>> = {
            let mut map = lock(&self.sessions);
            map.drain().map(|(_, entry)| entry).collect()
        };
        for entry in &drained {
            entry.close_sync();
        }
        drained
    }

    pub async fn shutdown_async(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let drained: Vec<Arc<SessionEntry>> = {
            let mut map = lock(&self.sessions);
            map.drain().map(|(_, entry)| entry).collect()
        };
        let mut set = JoinSet::new();
        for entry in drained {
            entry.close_sync();
            let fallback = self.config.cancel_fallback;
            set.spawn(async move { close_driver_entry(&entry, fallback).await });
        }
        while set.join_next().await.is_some() {}
    }
}

impl Drop for ConnectionState {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Ok(map) = self.sessions.get_mut() {
            for (_, entry) in map.drain() {
                entry.close_sync();
            }
        }
    }
}

#[cfg(test)]
mod tests;
