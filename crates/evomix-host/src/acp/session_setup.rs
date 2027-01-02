use std::sync::Arc;

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    LoadSessionResponse, Meta, NewSessionResponse, ResumeSessionResponse, SessionId, SessionUpdate,
};
use agent_client_protocol::{Client, Error as AcpError, RequestCancellation};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch};

use crate::acp::agent_end::{AgentEnd, EndState};
use crate::acp::driver::{CreatedSession, DriverError, DriverSession, LoadedSession, SessionSpec};
use crate::acp::error::from_driver_error;
use crate::acp::fault_notice::{FaultNotice, watch_fault};
use crate::acp::hooks::{HookReceiver, HookReceiverConfig};
use crate::acp::outgoing::{
    AcpUpdateQueue, OwnWorkState, QueueParts, QueueRelease, UpdateLoss, UpdateSender,
};
use crate::acp::session::{ConnectionState, StartGuard};
use crate::acp::session_entry::SessionEntry;
use crate::acp::session_parts::{ParsedParts, SessionKind, SessionParts, parse_parts};
use crate::acp::tools::ToolHandle;
use crate::acp::{hook_event_channel, token};

struct PreparedEnv {
    hooks: HookReceiver,
    updates: UpdateSender,
    own_work: Arc<OwnWorkState>,
    tools: ToolHandle,
    forwarder_handle: tokio::task::JoinHandle<()>,
    hook_rx: Option<crate::acp::hook_types::HookEventStream>,
    /// Opened by the caller once the answer is written; `None` when the queue already runs.
    release: Option<QueueRelease>,
    loss: Arc<UpdateLoss>,
}

impl PreparedEnv {
    fn close(&self) {
        self.hooks.close();
        self.forwarder_handle.abort();
    }
}

/// A new session's queue waits for its answer; a loaded or resumed session replays its history through its queue first, so that queue runs at once.
fn queue_hold(kind: SessionKind, release: QueueRelease) -> Option<QueueRelease> {
    match kind {
        SessionKind::New => Some(release),
        SessionKind::Load | SessionKind::Resume => {
            release.open();
            None
        }
    }
}

async fn prepare_env(
    state: &Arc<ConnectionState>,
    session_id: &SessionId,
    cx: &ConnectionTo<Client>,
    kind: SessionKind,
) -> Result<PreparedEnv, AcpError> {
    let own_work = Arc::new(OwnWorkState::default());
    let QueueParts {
        updates,
        forwarder: forwarder_handle,
        release,
        loss,
    } = AcpUpdateQueue::start(
        session_id.clone(),
        cx.clone(),
        state.config.update_queue_capacity,
        state.outbound.clone(),
        state.notices(),
        own_work.clone(),
    );
    let release = queue_hold(kind, release);
    let (hook_tx, hook_rx) = hook_event_channel(state.config.hook_queue_capacity);
    let tools = ToolHandle::new(
        session_id.clone(),
        updates.clone(),
        state.config.pairing_wait,
    );
    let hooks = match HookReceiver::start(
        HookReceiverConfig {
            session_id: session_id.clone(),
            approval_expiry: state.config.approval_expiry,
            pairing_wait: state.config.pairing_wait,
        },
        state.permission_channel()?,
        tools.clone(),
        hook_tx,
    )
    .await
    {
        Ok(receiver) => receiver,
        Err(error) => {
            forwarder_handle.abort();
            return Err(AcpError::into_internal_error(error));
        }
    };
    Ok(PreparedEnv {
        hooks,
        updates,
        own_work,
        tools,
        forwarder_handle,
        hook_rx: Some(hook_rx),
        release,
        loss,
    })
}

/// What the driver started: the session, the history to replay and the meta of its response.
struct Started {
    session: Box<dyn DriverSession>,
    history: Vec<SessionUpdate>,
    meta: Option<Meta>,
}

impl Started {
    fn created(created: CreatedSession) -> Self {
        Self {
            session: created.session,
            history: Vec::new(),
            meta: created.meta,
        }
    }

    fn loaded(loaded: LoadedSession) -> Self {
        Self {
            session: loaded.session,
            history: loaded.history,
            meta: loaded.meta,
        }
    }
}

/// The answer to a start, with the release of its queue, which the caller opens once the answer is written.
pub(crate) struct StartAnswer {
    pub(crate) response: Value,
    pub(crate) release: Option<QueueRelease>,
    /// Opens the session for prompts once the answer of a load is written; `None` when it takes them already.
    pub(crate) mark_ready: Option<watch::Sender<bool>>,
}

/// Starts the driver's session on a task of its own, so a panic of the driver becomes an error.
fn spawn_driver_startup(
    state: &ConnectionState,
    kind: SessionKind,
    spec: SessionSpec,
) -> tokio::task::JoinHandle<Result<Started, DriverError>> {
    let driver = state.driver.clone();
    tokio::spawn(async move {
        match kind {
            SessionKind::New => driver.create_session(spec).await.map(Started::created),
            SessionKind::Load => driver.load_session(spec).await.map(Started::loaded),
            SessionKind::Resume => driver.resume_session(spec).await.map(Started::created),
        }
    })
}

async fn await_driver_startup(
    state: &ConnectionState,
    task: &mut tokio::task::JoinHandle<Result<Started, DriverError>>,
    env: &PreparedEnv,
    session_id: &SessionId,
) -> Result<Started, AcpError> {
    let failure = |message: String| {
        crate::acp::error::from_driver_error(&DriverError::general(message), &session_id.0)
    };
    match tokio::time::timeout(state.config.session_ready_timeout, &mut *task).await {
        Ok(Ok(Ok(started))) => Ok(started),
        Ok(Ok(Err(driver_error))) => {
            env.close();
            Err(crate::acp::error::from_driver_error(
                &driver_error,
                &session_id.0,
            ))
        }
        Ok(Err(error)) if error.is_panic() => {
            env.close();
            Err(failure(
                "The driver panicked while starting the session.".to_owned(),
            ))
        }
        Ok(Err(error)) => {
            env.close();
            Err(failure(format!(
                "The driver's start task ended before it answered: {error}"
            )))
        }
        Err(_) => {
            task.abort();
            env.close();
            Err(AcpError::new(
                agent_client_protocol::ErrorCode::new(crate::acp::error::MODEL_FAILURE_CODE),
                format!(
                    "The session did not finish starting within {} seconds, so it was stopped, please try again.",
                    state.config.session_ready_timeout.as_secs_f64()
                ),
            )
            .data(Some(serde_json::json!({"kind": "startup_timeout"}))))
        }
    }
}

fn build_entry(
    session_id: SessionId,
    env: PreparedEnv,
    session: Box<dyn DriverSession>,
    hook_faults: watch::Receiver<Option<String>>,
    end: Arc<EndState>,
    ready: bool,
) -> Arc<SessionEntry> {
    let driver_session: Arc<dyn DriverSession> = Arc::from(session);
    let (closing, closing_rx) = watch::channel(false);
    let notice = Arc::new(FaultNotice::new(hook_faults.clone()));
    tokio::spawn(watch_fault(
        notice.clone(),
        hook_faults.clone(),
        closing_rx,
        env.updates.clone(),
    ));
    Arc::new(SessionEntry {
        session_id,
        hooks: env.hooks,
        tools: env.tools,
        updates: env.updates,
        loss: env.loss,
        own_work: env.own_work,
        own_work_cancels: std::sync::Mutex::new(Vec::new()),
        driver_session,
        forwarder_task: std::sync::Mutex::new(Some(env.forwarder_handle)),
        turn: std::sync::Mutex::new(None),
        closed: std::sync::atomic::AtomicBool::new(false),
        close_started: std::sync::atomic::AtomicBool::new(false),
        close_ok: std::sync::atomic::AtomicBool::new(false),
        close_failure: std::sync::Mutex::new(None),
        close_finished: watch::channel(false).0,
        hook_faults,
        end,
        notice,
        closing,
        ready: watch::channel(ready).0,
        turn_ended: watch::channel(0).0,
        client_cancels: watch::channel(0).0,
        waiting_prompt: std::sync::atomic::AtomicBool::new(false),
    })
}

async fn replay_history(
    entry: &SessionEntry,
    history: Vec<SessionUpdate>,
) -> Result<(), DriverError> {
    for update in history {
        entry.updates.send(update).await?;
    }
    entry.updates.flush().await
}

fn session_response(
    kind: SessionKind,
    session_id: SessionId,
    meta: Option<Meta>,
) -> Result<Value, AcpError> {
    match kind {
        SessionKind::New => to_value(NewSessionResponse::new(session_id).meta(meta)),
        SessionKind::Load => to_value(LoadSessionResponse::new().meta(meta)),
        SessionKind::Resume => to_value(ResumeSessionResponse::new().meta(meta)),
    }
}

/// What a start has resolved before its driver runs, kept for the entry it builds.
struct StartIdentity {
    kind: SessionKind,
    session_id: SessionId,
    hook_faults: watch::Receiver<Option<String>>,
    end: Arc<EndState>,
}

pub(crate) async fn start_session(
    state: &Arc<ConnectionState>,
    cx: &ConnectionTo<Client>,
    parts: SessionParts,
    cancellation: RequestCancellation,
) -> Result<StartAnswer, AcpError> {
    if state.closed.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(AcpError::request_cancelled());
    }
    let ParsedParts {
        mcp_servers,
        model,
        permission_mode,
    } = parse_parts(&parts)?;
    let kind = parts.kind;
    let session_id = match parts.requested_id.clone() {
        Some(id) => id,
        None => SessionId::new(token::random_uuid_v4().map_err(AcpError::into_internal_error)?),
    };
    let mut guard = tokio::select! {
        biased;
        () = cancellation.cancelled() => return Err(AcpError::request_cancelled()),
        () = state.outbound.closed() => return Err(AcpError::request_cancelled()),
        started = ConnectionState::begin_start(state, &session_id.0) => started?,
    };
    let mut env = prepare_env(state, &session_id, cx, kind).await?;
    if state.closed.load(std::sync::atomic::Ordering::SeqCst) {
        env.close();
        return Err(AcpError::request_cancelled());
    }
    let hook_events = env.hook_rx.take().ok_or_else(AcpError::internal_error)?;
    // Taken before the stream moves into the driver, which owns it from then on.
    let hook_faults = hook_events.fault_watch();
    let end = Arc::new(EndState::new(
        Handle::current(),
        state.config.close_deadline,
    ));
    // The driver holds this sender while its program runs; see `SessionSpec::program_end`.
    let (program_end, program_ended) = oneshot::channel();
    guard.watch_program(program_ended);
    let spec = SessionSpec {
        session_id: session_id.clone(),
        cwd: parts.cwd,
        model,
        permission_mode,
        mcp_servers,
        settings_path: env.hooks.settings_path().to_path_buf(),
        updates: env.updates.clone(),
        tools: env.tools.clone(),
        hook_events,
        terminal_questions: env.hooks.terminal_questions(env.updates.clone()),
        agent_end: AgentEnd::new(end.clone()),
        program_end,
    };
    let identity = StartIdentity {
        kind,
        session_id,
        hook_faults,
        end,
    };
    let startup = spawn_driver_startup(state, kind, spec);
    let started =
        wait_for_startup(state, startup, &env, &identity.session_id, &cancellation).await?;
    finish_start(state, guard, env, started, identity).await
}

/// Waits for the driver's start, which stops when the request is cancelled or its connection ends.
async fn wait_for_startup(
    state: &ConnectionState,
    mut startup: tokio::task::JoinHandle<Result<Started, DriverError>>,
    env: &PreparedEnv,
    session_id: &SessionId,
    cancellation: &RequestCancellation,
) -> Result<Started, AcpError> {
    let outcome = tokio::select! {
        biased;
        () = cancellation.cancelled() => None,
        () = state.outbound.closed() => None,
        started = await_driver_startup(state, &mut startup, env, session_id) => Some(started),
    };
    match outcome {
        Some(started) => started,
        None => {
            startup.abort();
            env.close();
            Err(AcpError::request_cancelled())
        }
    }
}

/// Registers the started session, replays its history and answers the start.
async fn finish_start(
    state: &ConnectionState,
    guard: StartGuard,
    mut env: PreparedEnv,
    started: Started,
    identity: StartIdentity,
) -> Result<StartAnswer, AcpError> {
    let StartIdentity {
        kind,
        session_id,
        hook_faults,
        end,
    } = identity;
    let Started {
        session,
        history,
        meta,
    } = started;
    let release = env.release.take();
    // A load takes no prompts until its history and its answer are out; the others are ready at once.
    let ready = kind != SessionKind::Load;
    let entry = build_entry(
        session_id.clone(),
        env,
        session,
        hook_faults,
        end.clone(),
        ready,
    );
    let mark_ready = (!ready).then(|| entry.ready.clone());
    publish_entry(state, guard, &entry, &end).await?;
    // A new session has no history, and its queue waits for the answer, so nothing is flushed before it.
    if kind != SessionKind::New
        && let Err(error) = replay_history(&entry, history).await
    {
        // The client never got this session's answer, so its updates are not a loss to report.
        entry.loss.discard();
        entry.close_sync();
        entry.close_unawaited(state.config.close_deadline).await;
        return Err(from_driver_error(&error, &session_id.0));
    }
    Ok(StartAnswer {
        response: session_response(kind, session_id, meta)?,
        release,
        mark_ready,
    })
}

/// Registers the started session; a session whose end came before it is registered starts that end now.
async fn publish_entry(
    state: &ConnectionState,
    mut guard: StartGuard,
    entry: &Arc<SessionEntry>,
    end: &EndState,
) -> Result<(), AcpError> {
    match guard.publish(entry.clone()) {
        Ok(Some(old)) => {
            // An ended session keeps the updates its client has not read, so it is closed as an unawaited end.
            let deadline = state.config.close_deadline;
            tokio::spawn(async move { old.close_unawaited(deadline).await });
        }
        Ok(None) => {}
        Err(error) => {
            // Registered with the id released in the same step, so the close that refused this start finds the entry.
            guard.register_refused(entry.clone());
            entry.loss.discard();
            entry.close_sync();
            entry.close_unawaited(state.config.close_deadline).await;
            return Err(error);
        }
    }
    if end.attach(entry) {
        entry.on_agent_end();
    }
    Ok(())
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, AcpError> {
    serde_json::to_value(value).map_err(AcpError::into_internal_error)
}
