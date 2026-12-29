//! Regression: sessions closed after their runtime stopped must cancel turns without panicking.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::{
    ContentBlock, RequestPermissionRequest, RequestPermissionResponse, SessionId,
};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use crate::acp::driver::{
    BoxFuture, Driver, DriverError, DriverSession, LoadedSession, SessionSpec, TurnOutcome,
};
use crate::acp::hook_event_channel;
use crate::acp::hooks::{HookReceiver, HookReceiverConfig};
use crate::acp::outgoing::UpdateSender;
use crate::acp::permissions::{PermissionChannel, PermissionRequestHandle};
use crate::acp::router::AcpServerConfig;
use crate::acp::session::{ConnectionState, SessionEntry};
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
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>> {
        Box::pin(async { Err::<Box<dyn DriverSession>, _>(DriverError::general("unused")) })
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
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>> {
        Box::pin(async { Err::<Box<dyn DriverSession>, _>(DriverError::general("unused")) })
    }
}

async fn build_entry() -> Result<Arc<SessionEntry>, Box<dyn std::error::Error>> {
    let session_id = SessionId::new("session-without-runtime");
    let (updates_sender, _updates_receiver) = mpsc::unbounded_channel();
    let updates = UpdateSender::from_channel(updates_sender);
    let tools = ToolHandle::new(session_id.clone(), updates.clone(), Duration::ZERO);
    let (hook_events, _hook_stream) = hook_event_channel(8);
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
        driver_session: Arc::new(IdleSession),
        forwarder_task: Mutex::new(None),
        turn: Mutex::new(None),
        closed: AtomicBool::new(false),
        close_started: AtomicBool::new(false),
    }))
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
