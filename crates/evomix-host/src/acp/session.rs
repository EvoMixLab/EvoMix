use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{Client, Error as AcpError};
use tokio::task::JoinSet;

use crate::acp::client_cancel::ClientCancels;
use crate::acp::driver::Driver;
use crate::acp::error::session_already_open;
use crate::acp::outbound_budget::UpdateBudget;
use crate::acp::permission_channel::AcpPermissionChannel;
use crate::acp::permissions::PermissionChannel;
use crate::acp::router::AcpServerConfig;
use crate::acp::session_entry::{SessionEntry, close_driver_entry, lock};

/// Holds a session id from the start of its driver until the session is published or the start fails.
pub(crate) struct StartGuard {
    state: Arc<ConnectionState>,
    session_id: String,
    armed: bool,
}

impl StartGuard {
    /// Registers the started session and returns the entry it replaced; a close or shutdown during the start refuses it.
    pub fn publish(
        mut self,
        entry: Arc<SessionEntry>,
    ) -> Result<Option<Arc<SessionEntry>>, AcpError> {
        self.armed = false;
        let state = self.state.clone();
        let mut starting = lock(&state.starting);
        let close_requested = starting
            .remove(&self.session_id)
            .ok_or_else(AcpError::internal_error)?;
        if close_requested || state.closed.load(Ordering::SeqCst) {
            return Err(AcpError::request_cancelled());
        }
        Ok(state.register_session(entry))
    }
}

impl Drop for StartGuard {
    fn drop(&mut self) {
        if self.armed {
            lock(&self.state.starting).remove(&self.session_id);
        }
    }
}

/// Keeps a session id reserved while its driver closes; dropping it releases the id.
struct CloseReservation<'state> {
    starting: &'state Mutex<HashMap<String, bool>>,
    session_id: String,
}

impl Drop for CloseReservation<'_> {
    fn drop(&mut self) {
        lock(self.starting).remove(&self.session_id);
    }
}

pub(crate) struct ConnectionState {
    pub driver: Arc<dyn Driver>,
    pub config: AcpServerConfig,
    pub initialized: AtomicBool,
    pub closed: AtomicBool,
    pub sessions: Mutex<HashMap<String, Arc<SessionEntry>>>,
    /// Session ids whose driver is starting, with whether a close arrived meanwhile; locked before `sessions`.
    starting: Mutex<HashMap<String, bool>>,
    connection: OnceLock<ConnectionTo<Client>>,
    permission_channel: OnceLock<Arc<dyn PermissionChannel>>,
    /// Outgoing permission requests the client may cancel, shared by every session of this connection.
    pub(crate) client_cancels: Arc<ClientCancels>,
    /// Bounds the `session/update` frames that wait in the SDK's outbound queue.
    pub(crate) update_budget: UpdateBudget,
}

impl ConnectionState {
    pub fn new(driver: Arc<dyn Driver>, config: AcpServerConfig) -> Self {
        let update_budget = UpdateBudget::new(config.update_queue_capacity);
        Self {
            driver,
            config,
            initialized: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            sessions: Mutex::new(HashMap::new()),
            starting: Mutex::new(HashMap::new()),
            connection: OnceLock::new(),
            permission_channel: OnceLock::new(),
            client_cancels: Arc::new(ClientCancels::default()),
            update_budget,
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
        let created: Arc<dyn PermissionChannel> = Arc::new(AcpPermissionChannel::new(
            connection,
            self.client_cancels.clone(),
        ));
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

    /// Holds `session_id` for a start; refused while the id is open or already starting.
    pub fn begin_start(state: &Arc<Self>, session_id: &str) -> Result<StartGuard, AcpError> {
        let mut starting = lock(&state.starting);
        let open = state
            .get_session(session_id)
            .is_some_and(|entry| !entry.is_closed());
        if open || starting.contains_key(session_id) {
            return Err(session_already_open(session_id));
        }
        starting.insert(session_id.to_owned(), false);
        Ok(StartGuard {
            state: state.clone(),
            session_id: session_id.to_owned(),
            armed: true,
        })
    }

    /// A session that is still starting is marked for close, and its start then refuses itself.
    /// The id stays reserved until the driver has closed, so a start for it cannot overlap the close.
    pub async fn close_session(&self, session_id: &str) {
        let Some(entry) = self.detach_for_close(session_id) else {
            return;
        };
        let _reservation = CloseReservation {
            starting: &self.starting,
            session_id: session_id.to_owned(),
        };
        close_driver_entry(&entry, self.config.cancel_fallback).await;
    }

    /// Takes a session out of the map and reserves its id; an in-flight start is only marked for close.
    fn detach_for_close(&self, session_id: &str) -> Option<Arc<SessionEntry>> {
        let mut starting = lock(&self.starting);
        if let Some(close_requested) = starting.get_mut(session_id) {
            *close_requested = true;
            return None;
        }
        let entry = lock(&self.sessions).remove(session_id)?;
        starting.insert(session_id.to_owned(), true);
        Some(entry)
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
        self.update_budget.close();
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
        self.update_budget.close();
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
