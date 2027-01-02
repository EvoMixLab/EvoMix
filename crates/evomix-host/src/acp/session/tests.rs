//! Regression: sessions closed after their runtime stopped must cancel turns without panicking.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::{
    ContentBlock, RequestPermissionRequest, RequestPermissionResponse, SessionId, SessionUpdate,
};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};

use crate::acp::agent_end::{AgentEnd, EndState};
use crate::acp::driver::{
    BoxFuture, CreatedSession, Driver, DriverError, DriverSession, LoadedSession, SessionSpec,
    TurnOutcome,
};
use crate::acp::fault_notice::FaultNotice;
use crate::acp::hook_event_channel;
use crate::acp::hooks::{HookReceiver, HookReceiverConfig};
use crate::acp::outgoing::{Notice, OwnWorkState, UpdateLoss, UpdateSender, UpdateSink};
use crate::acp::permissions::{PermissionChannel, PermissionRequestHandle};
use crate::acp::router::AcpServerConfig;
use crate::acp::session::ConnectionState;
use crate::acp::session_close::close_driver_entry;
use crate::acp::session_entry::SessionEntry;
use crate::acp::tools::ToolHandle;

struct SilentPermissions;

impl PermissionChannel for SilentPermissions {
    fn send_permission_request(
        &self,
        _request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse> {
        PermissionRequestHandle {
            request_id: Value::Null,
            response: Box::pin(std::future::pending::<
                Result<RequestPermissionResponse, AcpError>,
            >()),
        }
    }

    fn cancel_request(&self, _request_id: &Value) {}
}

struct IdleSession;

impl DriverSession for IdleSession {
    fn prompt(
        &self,
        _prompt: Vec<ContentBlock>,
    ) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        Box::pin(std::future::pending::<Result<TurnOutcome, DriverError>>())
    }

    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok::<(), DriverError>(()) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok::<(), DriverError>(()) })
    }
}

/// Session methods are never reached: these tests only close connections.
struct UnusedDriver;

impl Driver for UnusedDriver {
    fn create_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        Box::pin(async { Err::<CreatedSession, _>(DriverError::general("unused")) })
    }

    fn load_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<LoadedSession, DriverError>> {
        Box::pin(async { Err::<LoadedSession, _>(DriverError::general("unused")) })
    }

    fn resume_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        Box::pin(async { Err::<CreatedSession, _>(DriverError::general("unused")) })
    }
}

async fn build_entry() -> Result<Arc<SessionEntry>, Box<dyn std::error::Error>> {
    build_entry_with(Arc::new(IdleSession)).await
}

async fn build_entry_with(
    driver_session: Arc<dyn DriverSession>,
) -> Result<Arc<SessionEntry>, Box<dyn std::error::Error>> {
    let (updates_sender, _updates_receiver) = mpsc::channel(8);
    let updates = UpdateSender::from_channel(updates_sender);
    build_entry_with_updates(driver_session, updates, None).await
}

async fn build_entry_with_updates(
    driver_session: Arc<dyn DriverSession>,
    updates: UpdateSender,
    forwarder: Option<tokio::task::JoinHandle<()>>,
) -> Result<Arc<SessionEntry>, Box<dyn std::error::Error>> {
    let session_id = SessionId::new("session-without-runtime");
    let tools = ToolHandle::new(session_id.clone(), updates.clone(), Duration::ZERO);
    let (hook_events, hook_stream) = hook_event_channel(8);
    let config = HookReceiverConfig {
        session_id: session_id.clone(),
        approval_expiry: Duration::from_secs(30),
        pairing_wait: Duration::ZERO,
    };
    let hooks = HookReceiver::start(
        config,
        Arc::new(SilentPermissions),
        tools.clone(),
        hook_events,
    )
    .await?;
    Ok(Arc::new(SessionEntry {
        session_id,
        hooks,
        tools,
        updates,
        loss: Arc::new(UpdateLoss::untracked()),
        own_work: Arc::new(OwnWorkState::default()),
        own_work_cancels: Mutex::new(Vec::new()),
        driver_session,
        forwarder_task: Mutex::new(forwarder),
        turn: Mutex::new(None),
        closed: AtomicBool::new(false),
        close_started: AtomicBool::new(false),
        close_ok: AtomicBool::new(false),
        close_failure: Mutex::new(None),
        close_finished: watch::channel(false).0,
        hook_faults: hook_stream.fault_watch(),
        end: Arc::new(EndState::new(Handle::current(), Duration::ZERO)),
        notice: Arc::new(FaultNotice::new(hook_stream.fault_watch())),
        closing: watch::channel(false).0,
        ready: watch::channel(true).0,
        turn_ended: watch::channel(0).0,
        client_cancels: watch::channel(0).0,
        waiting_prompt: AtomicBool::new(false),
    }))
}

/// Counts the `cancel` calls that reach the driver; its prompt never finishes.
#[derive(Default)]
struct CountingSession {
    cancels: AtomicUsize,
}

impl DriverSession for CountingSession {
    fn prompt(
        &self,
        _prompt: Vec<ContentBlock>,
    ) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        Box::pin(std::future::pending::<Result<TurnOutcome, DriverError>>())
    }

    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok::<(), DriverError>(()) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok::<(), DriverError>(()) })
    }
}

#[tokio::test]
async fn cancel_reaches_the_driver_once_while_its_prompt_runs()
-> Result<(), Box<dyn std::error::Error>> {
    let driver = Arc::new(CountingSession::default());
    let entry = build_entry_with(driver.clone()).await?;
    let (control, _cancel_rx) = entry.start_turn().ok_or("turn did not start")?;

    control
        .start_driver_prompt(|| ())
        .ok_or("prompt did not start")?;
    entry.cancel_if_turn_active();
    entry.cancel_if_turn_active();
    let cancelled_by = Instant::now() + Duration::from_secs(2);
    while driver.cancels.load(Ordering::SeqCst) == 0 {
        if Instant::now() >= cancelled_by {
            return Err("driver cancel was not reached".into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(driver.cancels.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn cancel_never_reaches_an_unstarted_or_idle_driver() -> Result<(), Box<dyn std::error::Error>>
{
    let driver = Arc::new(CountingSession::default());
    let entry = build_entry_with(driver.clone()).await?;

    let (control, _cancel_rx) = entry.start_turn().ok_or("turn did not start")?;
    entry.cancel_if_turn_active();
    assert!(control.start_driver_prompt(|| ()).is_none());
    entry.finish_turn(&control);

    let (control, _cancel_rx) = entry.start_turn().ok_or("turn did not start")?;
    control
        .start_driver_prompt(|| ())
        .ok_or("prompt did not start")?;
    assert!(control.finish_driver_prompt().is_none());
    entry.cancel_if_turn_active();
    assert_eq!(driver.cancels.load(Ordering::SeqCst), 0);
    Ok(())
}

/// Runs on threads of its own, because threads that wait for each other never come back.
#[tokio::test]
async fn an_end_inside_a_prompt_does_not_wait_for_a_cancel_that_comes_meanwhile()
-> Result<(), Box<dyn std::error::Error>> {
    let entry = build_entry().await?;
    entry.end.attach(&entry);
    let agent_end = AgentEnd::new(entry.end.clone());
    let (control, _cancel_rx) = entry.start_turn().ok_or("turn did not start")?;
    let (started, has_started) = std::sync::mpsc::channel();
    let prompted = entry.clone();
    std::thread::spawn(move || {
        control.start_driver_prompt(|| {
            let cancelled = prompted.clone();
            std::thread::spawn(move || cancelled.cancel_if_turn_active());
            while prompted.turn.try_lock().is_ok() {
                std::thread::yield_now();
            }
            agent_end.ended("the agent quit");
        });
        let _ = started.send(());
    });
    has_started
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "the prompt and the cancel wait for each other")?;
    Ok(())
}

#[tokio::test]
async fn no_turn_starts_after_the_end_even_before_the_close_has_begun()
-> Result<(), Box<dyn std::error::Error>> {
    let entry = build_entry().await?;
    entry.end.attach(&entry);
    AgentEnd::new(entry.end.clone()).ended("the agent quit");
    assert!(
        !entry.is_closed(),
        "the close runs in a task that has not run yet"
    );
    assert!(entry.start_turn().is_none());
    Ok(())
}

async fn connection_with_active_turn()
-> Result<(ConnectionState, watch::Receiver<bool>), Box<dyn std::error::Error>> {
    let state = ConnectionState::new(Arc::new(UnusedDriver), AcpServerConfig::default());
    let entry = build_entry().await?;
    let (_control, cancel_receiver) = entry.start_turn().ok_or("turn did not start")?;
    state.register_session(entry);
    Ok((state, cancel_receiver))
}

#[test]
fn close_after_runtime_stopped_cancels_turn_without_panicking()
-> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let entry = runtime.block_on(build_entry())?;
    let (_control, cancel_receiver) = entry.start_turn().ok_or("turn did not start")?;
    drop(runtime);

    entry.close_sync();

    assert!(*cancel_receiver.borrow());
    assert!(entry.is_closed());
    Ok(())
}

#[test]
fn dropping_connection_after_runtime_stopped_cancels_turn_without_panicking()
-> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (state, cancel_receiver) = runtime.block_on(connection_with_active_turn())?;
    drop(runtime);

    drop(state);

    assert!(*cancel_receiver.borrow());
    Ok(())
}

/// Its close finishes 300 ms later and records that it ran to the end.
struct SlowClose {
    closed: Arc<AtomicBool>,
}

impl DriverSession for SlowClose {
    fn prompt(
        &self,
        _prompt: Vec<ContentBlock>,
    ) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        Box::pin(std::future::pending::<Result<TurnOutcome, DriverError>>())
    }

    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok::<(), DriverError>(()) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        let closed = self.closed.clone();
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            closed.store(true, Ordering::SeqCst);
            Ok::<(), DriverError>(())
        })
    }
}

#[tokio::test]
async fn closing_a_session_waits_for_close_deadline_not_cancel_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    let closed = Arc::new(AtomicBool::new(false));
    let entry = build_entry_with(Arc::new(SlowClose {
        closed: closed.clone(),
    }))
    .await?;
    let session_id = entry.session_id.0.to_string();
    let config = AcpServerConfig {
        cancel_fallback: Duration::from_millis(100),
        close_deadline: Duration::from_secs(2),
        ..AcpServerConfig::default()
    };
    let state = ConnectionState::new(Arc::new(UnusedDriver), config);
    state.register_session(entry);

    state
        .close_session(&session_id)
        .await
        .map_err(|failure| format!("{failure:?}"))?;

    assert!(
        closed.load(Ordering::SeqCst),
        "close runs to completion within close_deadline; cancel_fallback does not bound it"
    );
    Ok(())
}

/// A sink that takes one update and then never delivers another, as a client that stops reading.
struct StalledUpdates {
    taken: AtomicBool,
}

impl UpdateSink for StalledUpdates {
    fn send_update(&self, _update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        let first = !self.taken.swap(true, Ordering::SeqCst);
        Box::pin(async move {
            if first {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
            Ok(())
        })
    }

    fn send_notice(&self, _notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(std::future::pending())
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test(start_paused = true)]
async fn closing_a_session_is_bounded_when_its_client_stops_reading()
-> Result<(), Box<dyn std::error::Error>> {
    let updates = UpdateSender::new(StalledUpdates {
        taken: AtomicBool::new(false),
    });
    let forwarder = tokio::spawn(std::future::pending::<()>());
    let entry = build_entry_with_updates(Arc::new(IdleSession), updates, Some(forwarder)).await?;
    entry
        .tools
        .bind_tool_use("toolu_open", "Bash", &serde_json::json!({}), None)
        .await;

    let started = tokio::time::Instant::now();
    let failure = close_driver_entry(&entry, Duration::from_secs(15))
        .await
        .err()
        .ok_or("the close answered without reporting the dropped updates")?;

    let elapsed = started.elapsed();
    assert!(
        failure.driver.is_none() && failure.updates_lost,
        "the dropped updates are reported, and the driver did not fail: {failure:?}"
    );
    assert!(
        elapsed >= Duration::from_secs(5) && elapsed < Duration::from_secs(60),
        "the close waits for the update limit, and is bounded although the client takes no more updates: {elapsed:?}"
    );
    Ok(())
}

/// A turn that ignored cancel keeps its answer back while its notice waits for a client that reads nothing, so in this
/// test it never answers.
#[tokio::test(start_paused = true)]
async fn a_close_of_a_stopped_turn_does_not_wait_for_an_answer_that_never_comes()
-> Result<(), Box<dyn std::error::Error>> {
    let entry = build_entry().await?;
    let (_control, _cancel_rx) = entry.start_turn().ok_or("turn did not start")?;
    entry.close_stopped_turn(Duration::from_secs(15)).await;

    let started = tokio::time::Instant::now();
    tokio::time::timeout(
        Duration::from_secs(60),
        entry.close_unawaited(Duration::from_secs(15)),
    )
    .await
    .map_err(|_| "the close kept waiting for a stopped turn that never answers")?;
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "the close waits for the stopped turn at most PROMPT_STOP_WAIT, then for its window: {elapsed:?}"
    );
    Ok(())
}

/// The same wait, seen from a connection that ends while its only session is stopped like that.
#[tokio::test(start_paused = true)]
async fn a_connection_that_ends_does_not_wait_for_a_stopped_turn_that_never_answers()
-> Result<(), Box<dyn std::error::Error>> {
    let entry = build_entry().await?;
    let (_control, _cancel_rx) = entry.start_turn().ok_or("turn did not start")?;
    entry.close_stopped_turn(Duration::from_secs(15)).await;
    let state = ConnectionState::new(Arc::new(UnusedDriver), AcpServerConfig::default());
    state.register_session(entry);

    let started = tokio::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(60), state.shutdown_async())
        .await
        .map_err(|_| "the connection end kept waiting for a stopped turn that never answers")?;
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "the connection end waits for the stopped turn at most PROMPT_STOP_WAIT, then for its window: {elapsed:?}"
    );
    Ok(())
}
