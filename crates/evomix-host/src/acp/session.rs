use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{Client, Error as AcpError};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;

use crate::acp::capabilities::ClientNotices;
use crate::acp::driver::Driver;
use crate::acp::error::{
    session_already_open, session_still_closing, session_still_starting, too_many_sessions,
};
use crate::acp::outbound_budget::OutboundBudget;
use crate::acp::outgoing::CLOSE_UPDATE_WAIT;
use crate::acp::permission_channel::AcpPermissionChannel;
use crate::acp::permissions::PermissionChannel;
use crate::acp::router::AcpServerConfig;
use crate::acp::session_close::{CloseFailure, close_driver_entry};
use crate::acp::session_entry::{SessionEntry, lock};

/// Open and starting sessions one connection may hold, since each open session keeps its driver running.
const MAX_OPEN_SESSIONS: usize = 32;

/// Holds a session id from the start of its driver until the session is published or the start fails.
pub(crate) struct StartGuard {
    state: Arc<ConnectionState>,
    session_id: String,
    armed: bool,
    /// Ends when the driver's program of this start has ended. Until then the id stays held, because a start that
    /// stopped can leave its program running.
    program_ended: Option<oneshot::Receiver<()>>,
}

impl StartGuard {
    /// Keeps the id held after this guard ends, until the sender of `program_ended` is dropped.
    pub fn watch_program(&mut self, program_ended: oneshot::Receiver<()>) {
        self.program_ended = Some(program_ended);
    }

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
        if !self.armed {
            return;
        }
        let Some(mut program_ended) = self.program_ended.take() else {
            release(&mut lock(&self.state.starting), &self.session_id);
            return;
        };
        // The driver drops its sender once the program has ended, so a receiver that is still empty means it runs.
        let running = matches!(
            program_ended.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        match tokio::runtime::Handle::try_current() {
            Ok(handle) if running => {
                let state = self.state.clone();
                let session_id = self.session_id.clone();
                handle.spawn(async move {
                    let _ = program_ended.await;
                    release(&mut lock(&state.starting), &session_id);
                });
            }
            _ => release(&mut lock(&self.state.starting), &self.session_id),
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
            return Err(if hold.close_requested {
                session_still_closing(session_id)
            } else {
                session_still_starting(session_id)
            });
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
            program_ended: None,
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
    pub async fn close_session(&self, session_id: &str) -> Result<(), CloseFailure> {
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

    /// Runs the driver close of a session taken out of the map. A failed driver close puts the session back, so its
    /// id stays held; dropped updates alone do not, because the driver has stopped by then.
    async fn close_detached(
        &self,
        session_id: &str,
        entry: Arc<SessionEntry>,
    ) -> Result<(), CloseFailure> {
        let reservation = CloseReservation {
            starting: &self.starting,
            session_id: session_id.to_owned(),
        };
        // The client closes the session, so its running prompt stops as by a cancel from the client.
        entry.cancel_if_turn_active();
        let outcome = close_driver_entry(&entry, self.config.close_deadline).await;
        match &outcome {
            Err(failure) if failure.driver.is_some() => {
                self.register_session(entry);
            }
            // The driver has stopped, so the entry is gone before its id is released.
            _ => drop(entry),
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

    fn drain_sessions(&self) -> Vec<Arc<SessionEntry>> {
        let mut map = lock(&self.sessions);
        map.drain().map(|(_, entry)| entry).collect()
    }

    /// Closes every session while the connection is still open, so a client that has closed only its input still reads
    /// the last updates. The notices of the sessions are waited for at most `CLOSE_UPDATE_WAIT`, then the output stops.
    pub async fn shutdown_async(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let drained = self.drain_sessions();
        let mut set = JoinSet::new();
        for entry in drained {
            // The connection ends, so each running turn stops as by a cancel from the client.
            entry.cancel_if_turn_active();
            let deadline = self.config.close_deadline;
            set.spawn(async move { entry.close_unawaited(deadline).await });
        }
        let mut notices = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Some(notice)) => notices.push(notice),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "session close task failed"),
            }
        }
        let _ = tokio::time::timeout(CLOSE_UPDATE_WAIT, async {
            for notice in notices {
                let _ = notice.await;
            }
        })
        .await;
        self.outbound.close();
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
