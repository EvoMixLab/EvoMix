use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionId;
use axum::Json;
use axum::Router;
use axum::extract::{Path as AxumPath, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::acp::hook_ingress::{
    ToolAction, enqueue_non_permission, hook_status_body, parse_non_permission_event,
    spawn_tool_worker,
};
use crate::acp::hook_types::{HookEventSender, PermissionRequestHook};
use crate::acp::permission_flow::{CLOSED_DENY_MESSAGE, FlowInner, lock, run_permission};
use crate::acp::permissions::{
    INVALID_REQUEST_MESSAGE, PERMISSION_UNREADABLE_MESSAGE, PermissionChannel, deny_decision,
    permission_hook_reply,
};
use crate::acp::settings::{HOOK_EVENTS, TempSettings};
use crate::acp::token;
use crate::acp::tools::ToolHandle;

const MAX_HOOK_BODY_BYTES: usize = 32 * 1024 * 1024;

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
            approval_expiry: Duration::from_secs(1800),
            pairing_wait: Duration::from_millis(50),
        }
    }
}

struct RouteState {
    token: String,
    tools: ToolHandle,
    closed: Arc<AtomicBool>,
    flow: Arc<FlowInner>,
    hook_events: HookEventSender,
    tool_actions: mpsc::Sender<ToolAction>,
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
}

impl Inner {
    fn close_now(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.flow.closed.store(true, Ordering::SeqCst);
            self.flow.cancel_all_pending();
        }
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
            hook_events,
            tool_actions: tool_action_tx,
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
            }),
        })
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

    /// Stops accepting hooks, settles pending approvals with deny and removes the settings file.
    pub fn close(&self) {
        self.inner.close_now();
        if let Some(task) = lock(&self.inner.server_task).take() {
            task.abort();
        }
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
}

/// Serves hook requests until the returned sender fires.
fn serve_hooks(
    listener: tokio::net::TcpListener,
    route_state: Arc<RouteState>,
) -> (oneshot::Sender<()>, JoinHandle<()>) {
    let app = Router::new()
        .route("/hook/{token}/{event}", post(hook_endpoint))
        .fallback(not_found)
        .with_state(route_state);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        if let Err(error) = server.await {
            tracing::warn!(%error, "hook server stopped with an error");
        }
    });
    (shutdown_tx, task)
}

fn token_matches(expected: &str, provided: &str) -> bool {
    if expected.len() != provided.len() {
        return false;
    }
    let diff = expected
        .bytes()
        .zip(provided.bytes())
        .fold(0_u8, |acc, (left, right)| acc | (left ^ right));
    diff == 0
}

async fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Parses a PermissionRequest that can be answered, since a missing tool name or input would reach the client as null.
fn parse_permission_hook(body: &[u8]) -> Option<PermissionRequestHook> {
    match serde_json::from_slice::<PermissionRequestHook>(body) {
        Ok(hook) if !hook.tool_name.is_empty() && hook.tool_input.is_object() => Some(hook),
        Ok(_) => {
            tracing::warn!("rejected a PermissionRequest without a tool name or an input object");
            None
        }
        Err(error) => {
            // Only the error class is logged, because serde messages can quote the body.
            tracing::warn!(category = ?error.classify(), "rejected an unparseable PermissionRequest");
            None
        }
    }
}

async fn hook_endpoint(
    State(state): State<Arc<RouteState>>,
    AxumPath((token, event)): AxumPath<(String, String)>,
    request: Request,
) -> Response {
    // Checked before the body is read, so a wrong token cannot make the server buffer a large body.
    if !token_matches(&state.token, &token) || !HOOK_EVENTS.contains(&event.as_str()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = match axum::body::to_bytes(request.into_body(), MAX_HOOK_BODY_BYTES).await {
        Ok(body) => body,
        Err(error) => {
            tracing::warn!(hook = %event, %error, "hook body was refused");
            return refused_body_reply(&state, &event).await;
        }
    };
    if event == "PermissionRequest" {
        permission_reply(&state, &body).await
    } else {
        non_permission_reply(&state, &event, &body)
    }
}

/// An unreadable PermissionRequest is denied with a reason and shown as a failed tool call, because a
/// bare 413 reaches the user only as a failed hook.
async fn refused_body_reply(state: &RouteState, event: &str) -> Response {
    if event != "PermissionRequest" {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    if let Err(error) = state
        .tools
        .announce_refused_permission(PERMISSION_UNREADABLE_MESSAGE)
        .await
    {
        state.hook_events.report_fault(format!(
            "could not show a refused permission request: {error}"
        ));
    }
    let reply = permission_hook_reply(deny_decision(PERMISSION_UNREADABLE_MESSAGE, false));
    (StatusCode::OK, Json(reply)).into_response()
}

async fn permission_reply(state: &RouteState, body: &[u8]) -> Response {
    if state.closed.load(Ordering::SeqCst) {
        let reply = permission_hook_reply(deny_decision(CLOSED_DENY_MESSAGE, false));
        return (StatusCode::OK, Json(reply)).into_response();
    }
    let reply = match parse_permission_hook(body) {
        Some(hook) => run_permission(state.flow.clone(), hook).await,
        None => permission_hook_reply(deny_decision(INVALID_REQUEST_MESSAGE, false)),
    };
    (StatusCode::OK, Json(reply)).into_response()
}

fn non_permission_reply(state: &RouteState, event: &str, body: &[u8]) -> Response {
    if state.closed.load(Ordering::SeqCst) {
        return (StatusCode::OK, Json(json!({}))).into_response();
    }
    if serde_json::from_slice::<Value>(body).map_or(true, |value| !value.is_object()) {
        return (StatusCode::BAD_REQUEST, Json(json!({}))).into_response();
    }
    // Only the event name is logged: the body can hold conversation text.
    let Some(hook_event) = parse_non_permission_event(event, body) else {
        tracing::warn!(hook = %event, "hook body does not match its event schema");
        return (StatusCode::BAD_REQUEST, Json(json!({}))).into_response();
    };
    let delivered = enqueue_non_permission(
        &state.hook_events,
        &state.tool_actions,
        &state.tools,
        hook_event,
        body.len(),
    );
    let (status, body) = hook_status_body(delivered);
    (status, body).into_response()
}
