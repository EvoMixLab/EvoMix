use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionId;
use axum::Router;
use axum::middleware::from_fn;
use axum::routing::post;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::acp::driver::TerminalQuestions;
use crate::acp::hook_ingress::{QueuedAction, ToolAction, spawn_tool_worker};
use crate::acp::hook_replies::{RouteState, hook_endpoint, not_found};
use crate::acp::hook_types::HookEventSender;
use crate::acp::outgoing::UpdateSender;
use crate::acp::permission_flow::{FlowInner, lock};
use crate::acp::permissions::PermissionChannel;
use crate::acp::settings::{DEFAULT_APPROVAL_EXPIRY_SECS, TempSettings};
use crate::acp::token;
use crate::acp::tools::ToolHandle;

pub(crate) mod limits;
use limits::BoundedListener;

/// Configuration for one session's loopback hook HTTP receiver.
#[derive(Debug, Clone)]
pub struct HookReceiverConfig {
    pub session_id: SessionId,
    pub approval_expiry: Duration,
    pub pairing_wait: Duration,
}

impl Default for HookReceiverConfig {
    fn default() -> Self {
        Self {
            session_id: SessionId::new("session"),
            approval_expiry: Duration::from_secs(DEFAULT_APPROVAL_EXPIRY_SECS),
            pairing_wait: Duration::from_millis(50),
        }
    }
}

struct Inner {
    port: u16,
    base_url: String,
    settings_path: PathBuf,
    flow: Arc<FlowInner>,
    closed: Arc<AtomicBool>,
    temp_settings: Mutex<Option<TempSettings>>,
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    server_task: Mutex<Option<JoinHandle<()>>>,
    tool_task: Mutex<Option<JoinHandle<()>>>,
    tool_actions: tokio::sync::mpsc::Sender<QueuedAction>,
    hook_events: HookEventSender,
}

impl Inner {
    fn close_now(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.flow.closed.store(true, Ordering::SeqCst);
            self.flow.cancel_all_pending();
        }
        // Events that waited before the close never reach the driver.
        self.hook_events.end_stream();
        if let Some(sender) = lock(&self.shutdown_tx).take() {
            let _ = sender.send(());
        }
        if let Some(task) = lock(&self.tool_task).take() {
            task.abort();
        }
        // Dropping TempSettings removes the 0600 file and 0700 temp directory.
        drop(lock(&self.temp_settings).take());
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.close_now();
        if let Some(task) = lock(&self.server_task).take() {
            task.abort();
        }
    }
}

/// Per-session HTTP hook server bound to `127.0.0.1` on an OS-assigned port.
#[derive(Clone)]
pub struct HookReceiver {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for HookReceiver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HookReceiver")
            .field("port", &self.inner.port)
            .finish()
    }
}

impl HookReceiver {
    pub async fn start(
        config: HookReceiverConfig,
        permission_channel: Arc<dyn PermissionChannel>,
        tools: ToolHandle,
        hook_events: HookEventSender,
    ) -> std::io::Result<Self> {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let token = token::random_hex()?;
        let base_url = format!("http://127.0.0.1:{port}/hook/{token}");
        let settings_base = base_url.clone();
        let approval_expiry = config.approval_expiry;
        // The settings file is blocking file I/O, so it is written off the async workers.
        let temp_settings = tokio::task::spawn_blocking(move || {
            TempSettings::write(&settings_base, approval_expiry)
        })
        .await
        .map_err(std::io::Error::other)??;
        let settings_path = temp_settings.settings_path().to_path_buf();
        let flow = FlowInner::new(
            config.session_id,
            permission_channel,
            tools.clone(),
            config.approval_expiry,
        );
        let closed = Arc::new(AtomicBool::new(false));

        let (tool_action_tx, tool_task) = spawn_tool_worker(tools.clone());
        let route_state = Arc::new(RouteState {
            tools: tools.clone(),
            token,
            closed: closed.clone(),
            flow: flow.clone(),
            hook_events: hook_events.clone(),
            tool_actions: tool_action_tx.clone(),
        });
        let (shutdown_tx, server_task) = serve_hooks(listener, route_state);

        Ok(Self {
            inner: Arc::new(Inner {
                port,
                base_url,
                settings_path,
                flow,
                closed,
                temp_settings: Mutex::new(Some(temp_settings)),
                shutdown_tx: Mutex::new(Some(shutdown_tx)),
                server_task: Mutex::new(Some(server_task)),
                tool_task: Mutex::new(Some(tool_task)),
                tool_actions: tool_action_tx,
                hook_events,
            }),
        })
    }

    /// The questions that stand only in the terminal, asked through this session's permission channel.
    pub(crate) fn terminal_questions(&self, updates: UpdateSender) -> TerminalQuestions {
        TerminalQuestions::new(self.inner.flow.clone(), updates)
    }

    pub fn settings_path(&self) -> &Path {
        &self.inner.settings_path
    }

    pub fn port(&self) -> u16 {
        self.inner.port
    }

    /// Full loopback URL for `event`, containing this session's random token.
    pub fn hook_url(&self, event: &str) -> String {
        format!("{}/{}", self.inner.base_url, event.trim_start_matches('/'))
    }

    /// Waits until every tool action queued before this call has been applied, so a turn's end sees them all.
    pub(crate) async fn settle_tool_actions(&self) {
        let (applied, done) = oneshot::channel();
        if self
            .inner
            .tool_actions
            .send(QueuedAction::uncharged(ToolAction::Barrier(applied)))
            .await
            .is_ok()
        {
            // A worker that stopped has no actions left to apply, so its dropped waiter also settles.
            let _ = done.await;
        }
    }

    /// Stops accepting hooks, settles pending approvals with deny and removes the settings file.
    pub fn close(&self) {
        self.inner.close_now();
        if let Some(task) = lock(&self.inner.server_task).take() {
            task.abort();
        }
    }

    /// Refuses the permission requests from now on and denies the pending ones, while the hook events still reach the turn.
    pub(crate) fn refuse_permissions(&self) {
        self.inner.flow.closed.store(true, Ordering::SeqCst);
        self.inner.flow.cancel_all_pending();
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    pub fn pending_permission_count(&self) -> usize {
        self.inner.flow.pending_count()
    }

    /// Non-blocking: wakes all currently pending permission hooks to deny without interrupting the turn.
    pub fn cancel_pending_permissions(&self) {
        self.inner.flow.cancel_all_pending();
    }

    /// Clears the turn's cancel state, so the permission hooks of the next turn are asked again.
    pub(crate) fn begin_turn(&self) {
        self.inner.flow.begin_turn();
    }

    /// Clears the cancel state when the turn ends, so permission hooks after a cancelled turn are asked.
    pub(crate) fn end_turn(&self) {
        self.inner.flow.end_turn();
    }
}

/// Serves hook requests until the returned sender fires.
fn serve_hooks(
    listener: tokio::net::TcpListener,
    route_state: Arc<RouteState>,
) -> (oneshot::Sender<()>, JoinHandle<()>) {
    let app = Router::new()
        .route("/hook/{token}/{event}", post(hook_endpoint))
        .fallback(not_found)
        .layer(from_fn(limits::close_after_response))
        .with_state(route_state);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let listener = BoundedListener::new(listener);
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        if let Err(error) = server.await {
            tracing::warn!(%error, "hook server stopped with an error");
        }
    });
    (shutdown_tx, task)
}
