use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{Client, Error as AcpError};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::acp::capabilities::{ClientForms, ClientNotices};
use crate::acp::driver::{Driver, DriverError};
use crate::acp::error::{session_already_open, session_still_closing, too_many_sessions};
use crate::acp::outbound_budget::OutboundBudget;
use crate::acp::permission_channel::AcpPermissionChannel;
use crate::acp::permissions::PermissionChannel;
use crate::acp::router::AcpServerConfig;
use crate::acp::session_entry::{SessionEntry, close_and_log, close_driver_entry, lock};

/// Open and starting sessions one connection may hold, since each open session keeps its driver running.
const MAX_OPEN_SESSIONS: usize = 32;

/// Holds a session id from the start of its driver until the session is published or the start fails.
pub(crate) struct StartGuard {
    state: Arc<ConnectionState>,
    session_id: String,
    armed: bool,
}

impl StartGuard {
    /// Registers the started session and returns the entry it replaced; a close during the start
    /// refuses it while the id stays held.
    pub fn publish(
        &mut self,
        entry: Arc<SessionEntry>,
    ) -> Result<Option<Arc<SessionEntry>>, AcpError> {
        let state = self.state.clone();
        let mut starting = lock(&state.starting);
        let close_requested = starting
            .get(&self.session_id)
            .ok_or_else(AcpError::internal_error)?
            .close_requested;
        if close_requested || state.closed.load(Ordering::SeqCst) {
            return Err(AcpError::request_cancelled());
        }
        release(&mut starting, &self.session_id);
        self.armed = false;
        Ok(state.register_session(entry))
    }

    /// Registers a start that a close refused after its driver started, and frees the id in the same step,
    /// so the entry is counted once and the close that waits for the id finds it.
    pub fn register_refused(&mut self, entry: Arc<SessionEntry>) {
        let state = self.state.clone();
        let mut starting = lock(&state.starting);
        // Closed before it is registered, so no prompt can start a turn on it.
        entry.closed.store(true, Ordering::SeqCst);
        state.register_session(entry);
        release(&mut starting, &self.session_id);
        self.armed = false;
    }
}

impl Drop for StartGuard {
    fn drop(&mut self) {
        if self.armed {
            release(&mut lock(&self.state.starting), &self.session_id);
        }
    }
}

/// Keeps a session id held while its driver closes; dropping it releases the id.
struct CloseReservation<'state> {
    starting: &'state Mutex<HashMap<String, Hold>>,
    session_id: String,
}

impl Drop for CloseReservation<'_> {
    fn drop(&mut self) {
        release(&mut lock(self.starting), &self.session_id);
    }
}

/// A session id held by an in-flight start or by a close; the hold ends by releasing the id.
struct Hold {
    /// Set when a close arrives while the id is held; an in-flight start then refuses itself.
    close_requested: bool,
    /// Turns to `true` when the hold ends, which wakes every close that waits for it.
    released: watch::Sender<bool>,
}

impl Hold {
    fn new(close_requested: bool) -> Self {
        Self {
            close_requested,
            released: watch::channel(false).0,
        }
    }
}

/// Ends a hold and wakes the closes that waited for it.
fn release(starting: &mut HashMap<String, Hold>, session_id: &str) {
    if let Some(hold) = starting.remove(session_id) {
        hold.released.send_replace(true);
    }
}

/// Refuses a start for a held id; `closing` means the session's close has not ended, so the client must close it first.
fn held_id_refusal(session_id: &str, closing: bool) -> AcpError {
    if closing {
        session_still_closing(session_id)
    } else {
        session_already_open(session_id)
    }
}

/// What a close found for its session id.
enum Detach {
    /// The session was open, and this close tears down its driver.
    Closing(Arc<SessionEntry>),
    /// A start or close holds the id; this close waits for that hold to end, then looks again.
    Held(watch::Receiver<bool>),
    Absent,
}

/// What one look at a session id found for a start.
enum Attempt {
    Begun(StartGuard),
    /// The session has ended and its driver close still runs, so the start waits for that close and looks again.
    AwaitingClose(Arc<SessionEntry>),
}

pub(crate) struct ConnectionState {
    pub driver: Arc<dyn Driver>,
    pub config: AcpServerConfig,
    pub initialized: AtomicBool,
    pub closed: AtomicBool,
    pub sessions: Mutex<HashMap<String, Arc<SessionEntry>>>,
    /// Session ids held by an in-flight start or close; locked before `sessions`.
    starting: Mutex<HashMap<String, Hold>>,
    connection: OnceLock<ConnectionTo<Client>>,
    permission_channel: OnceLock<Arc<dyn PermissionChannel>>,
    /// Byte budget for every frame queued for the client; see `outbound_budget`.
    pub(crate) outbound: OutboundBudget,
    /// What the client asked for in `initialize`; a session reads it when it starts.
    notices: Mutex<ClientNotices>,
    /// What the client can show; a session reads it when it starts.
    forms: Mutex<ClientForms>,
}

impl ConnectionState {
    pub fn new(driver: Arc<dyn Driver>, config: AcpServerConfig) -> Self {
        let outbound = OutboundBudget::new();
        Self {
            driver,
            config,
            initialized: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            sessions: Mutex::new(HashMap::new()),
            starting: Mutex::new(HashMap::new()),
            connection: OnceLock::new(),
            permission_channel: OnceLock::new(),
            outbound,
            notices: Mutex::new(ClientNotices::default()),
            forms: Mutex::new(ClientForms::default()),
        }
    }

    pub fn ensure_connection(&self, cx: &ConnectionTo<Client>) {
        let _ = self.connection.set(cx.clone());
    }

    pub fn set_notices(&self, notices: ClientNotices) {
        *lock(&self.notices) = notices;
    }

    pub fn notices(&self) -> ClientNotices {
        *lock(&self.notices)
    }

    pub fn set_forms(&self, forms: ClientForms) {
        *lock(&self.forms) = forms;
    }

    pub fn forms(&self) -> ClientForms {
        *lock(&self.forms)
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
        let created: Arc<dyn PermissionChannel> =
            Arc::new(AcpPermissionChannel::new(connection, self.outbound.clone()));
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

    /// Holds `session_id` for a start. While an ended session's driver close runs, the start waits for it;
    /// otherwise it is refused while the id is open, closing or held, or at the connection limit.
    pub async fn begin_start(state: &Arc<Self>, session_id: &str) -> Result<StartGuard, AcpError> {
        loop {
            match state.attempt_start(session_id)? {
                Attempt::Begun(guard) => return Ok(guard),
                Attempt::AwaitingClose(entry) => entry.wait_driver_close_finished().await,
            }
        }
    }

    fn attempt_start(self: &Arc<Self>, session_id: &str) -> Result<Attempt, AcpError> {
        let mut starting = lock(&self.starting);
        if let Some(hold) = starting.get(session_id) {
            return Err(held_id_refusal(session_id, hold.close_requested));
        }
        let running = self
            .get_session(session_id)
            .filter(|entry| entry.driver_running());
        if let Some(entry) = running {
            if entry.is_ended() && !entry.close_finished() {
                return Ok(Attempt::AwaitingClose(entry));
            }
            return Err(held_id_refusal(session_id, entry.is_closed()));
        }
        if self.counted_sessions(&starting) >= MAX_OPEN_SESSIONS {
            return Err(too_many_sessions(MAX_OPEN_SESSIONS));
        }
        starting.insert(session_id.to_owned(), Hold::new(false));
        Ok(Attempt::Begun(StartGuard {
            state: self.clone(),
            session_id: session_id.to_owned(),
            armed: true,
        }))
    }

    /// Open sessions and holds together, which is what the connection limit counts.
    fn counted_sessions(&self, starting: &HashMap<String, Hold>) -> usize {
        let open = lock(&self.sessions)
            .values()
            .filter(|entry| entry.driver_running())
            .count();
        open + starting.len()
    }

    /// Closes the session, or waits for the start or close that holds its id and then looks again.
    pub async fn close_session(&self, session_id: &str) -> Result<(), DriverError> {
        loop {
            match self.detach_for_close(session_id) {
                Detach::Closing(entry) => return self.close_detached(session_id, entry).await,
                Detach::Held(mut released) => {
                    let _ = released.wait_for(|done| *done).await;
                }
                Detach::Absent => return Ok(()),
            }
        }
    }

    /// Runs the driver close of a session taken out of the map; a failed close puts the session back, so its id stays held.
    async fn close_detached(
        &self,
        session_id: &str,
        entry: Arc<SessionEntry>,
    ) -> Result<(), DriverError> {
        let reservation = CloseReservation {
            starting: &self.starting,
            session_id: session_id.to_owned(),
        };
        let outcome = close_driver_entry(&entry, self.config.close_deadline).await;
        match outcome {
            // The driver has stopped, so the entry is gone before its id is released.
            Ok(()) => drop(entry),
            Err(_) => {
                self.register_session(entry);
            }
        }
        drop(reservation);
        outcome
    }

    /// Takes a session out of the map and holds its id; an id that is already held is waited for instead.
    fn detach_for_close(&self, session_id: &str) -> Detach {
        let mut starting = lock(&self.starting);
        if let Some(hold) = starting.get_mut(session_id) {
            hold.close_requested = true;
            return Detach::Held(hold.released.subscribe());
        }
        let Some(entry) = lock(&self.sessions).remove(session_id) else {
            return Detach::Absent;
        };
        starting.insert(session_id.to_owned(), Hold::new(true));
        Detach::Closing(entry)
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
            let deadline = self.config.close_deadline;
            tokio::spawn(async move { close_and_log(&entry, deadline).await });
        }
    }

    fn drain_and_close_sync(&self) -> Vec<Arc<SessionEntry>> {
        self.closed.store(true, Ordering::SeqCst);
        self.outbound.close();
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
        self.outbound.close();
        let drained: Vec<Arc<SessionEntry>> = {
            let mut map = lock(&self.sessions);
            map.drain().map(|(_, entry)| entry).collect()
        };
        let mut set = JoinSet::new();
        for entry in drained {
            entry.close_sync();
            let deadline = self.config.close_deadline;
            set.spawn(async move { close_and_log(&entry, deadline).await });
        }
        while set.join_next().await.is_some() {}
    }
}

impl Drop for ConnectionState {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        let map = self
            .sessions
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for (_, entry) in map.drain() {
            entry.close_sync();
        }
    }
}

#[cfg(test)]
mod tests;
