//! Raw newline-delimited JSON-RPC test client over `DuplexStream` (no SDK on client side).

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use evomix_host::acp::{AcpServer, AcpServerConfig, Driver};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot, watch};

use crate::TestResult;
use crate::wire_pump::{Shared, lock, spawn_pump, write_line};

pub const FRAME_TIMEOUT: Duration = Duration::from_secs(3);

/// The stop window of the server: how long a close waits for work that Claude Code started itself to stop (`PROMPT_STOP_WAIT`).
pub const STOP_WINDOW: Duration = Duration::from_secs(5);

pub fn fast_config() -> AcpServerConfig {
    AcpServerConfig {
        approval_expiry: Duration::from_secs(60),
        pairing_wait: Duration::from_millis(30),
        cancel_fallback: Duration::from_secs(2),
        close_deadline: Duration::from_secs(2),
        update_queue_capacity: 256,
        hook_queue_capacity: 1024,
        session_ready_timeout: Duration::from_secs(2),
    }
}

pub struct PendingResponse {
    id: Value,
    receiver: oneshot::Receiver<Value>,
}

impl PendingResponse {
    pub fn id(&self) -> Value {
        self.id.clone()
    }

    pub async fn wait(self) -> TestResult<Value> {
        self.wait_within(FRAME_TIMEOUT).await
    }

    /// Waits up to `max` without consuming the call, so a later `wait` still gets the reply; `None` if none came in time.
    pub async fn reply_within(&mut self, max: Duration) -> Option<Value> {
        tokio::time::timeout(max, &mut self.receiver)
            .await
            .ok()?
            .ok()
    }

    pub async fn wait_within(self, max: Duration) -> TestResult<Value> {
        let received = tokio::time::timeout(max, self.receiver)
            .await
            .map_err(|_| "timed out waiting for matching response frame".to_string())?;
        received.map_err(|_| "response channel dropped before reply".into())
    }
}

#[derive(Clone)]
pub struct WireClient {
    shared: Arc<Shared>,
}

impl WireClient {
    pub fn start(driver: Arc<dyn Driver>) -> Self {
        Self::start_with(driver, fast_config())
    }

    pub fn start_with(driver: Arc<dyn Driver>, config: AcpServerConfig) -> Self {
        let (client_end, server_end) = tokio::io::duplex(256 * 1024);
        let (server_read, server_write) = tokio::io::split(server_end);
        let server = AcpServer::new(driver, config);
        let server_task =
            tokio::spawn(async move { server.serve(server_read, server_write).await });

        let (client_read, client_write) = tokio::io::split(client_end);
        let (perm_tx, perm_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            writer: AsyncMutex::new(client_write),
            pending: Mutex::new(HashMap::new()),
            raw_lines: Mutex::new(Vec::new()),
            notifications: Mutex::new(Vec::new()),
            perm_rx: AsyncMutex::new(perm_rx),
            auto_permission: Mutex::new(None),
            server_task: AsyncMutex::new(Some(server_task)),
            next_id: AtomicI64::new(1),
            reads: watch::Sender::new(true),
        });
        spawn_pump(BufReader::new(client_read).lines(), shared.clone(), perm_tx);
        Self { shared }
    }

    /// Whether the client takes what the server sends.
    pub fn set_reading(&self, reads: bool) {
        self.shared.reads.send_replace(reads);
    }

    pub async fn send_json(&self, value: &Value) -> TestResult<()> {
        let bytes = serde_json::to_vec(value)?;
        write_line(&self.shared.writer, &bytes).await
    }

    pub async fn send_text_line(&self, line: &str) -> TestResult<()> {
        write_line(&self.shared.writer, line.as_bytes()).await
    }

    pub async fn start_call(&self, method: &str, params: Value) -> TestResult<PendingResponse> {
        let id_num = self.shared.next_id.fetch_add(1, Ordering::SeqCst);
        let id = json!(id_num);
        let (sender, receiver) = oneshot::channel();
        lock(&self.shared.pending).insert(id.to_string(), sender);
        if let Err(err) = self
            .send_json(&json!({"jsonrpc": "2.0", "id": id_num, "method": method, "params": params}))
            .await
        {
            lock(&self.shared.pending).remove(&id.to_string());
            return Err(err);
        }
        Ok(PendingResponse { id, receiver })
    }

    pub async fn send_notification(&self, method: &str, params: Value) -> TestResult<()> {
        self.send_json(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await
    }

    pub async fn next_permission_request(&self) -> TestResult<Value> {
        let mut guard = self.shared.perm_rx.lock().await;
        tokio::time::timeout(FRAME_TIMEOUT, guard.recv())
            .await
            .map_err(|_| "timed out waiting for session/request_permission".to_string())?
            .ok_or_else(|| "permission inbox closed".into())
    }

    pub async fn next_permission_within(&self, max: Duration) -> TestResult<Option<Value>> {
        let mut guard = self.shared.perm_rx.lock().await;
        match tokio::time::timeout(max, guard.recv()).await {
            Ok(Some(value)) => Ok(Some(value)),
            Ok(None) => Err("permission inbox closed".into()),
            Err(_) => Ok(None),
        }
    }

    pub async fn respond(&self, id: Value, result: Value) -> TestResult<()> {
        self.send_json(&json!({"jsonrpc": "2.0", "id": id, "result": result}))
            .await
    }

    pub async fn respond_error(&self, id: Value, code: i32, message: &str) -> TestResult<()> {
        self.send_json(
            &json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
        )
        .await
    }

    pub async fn call(&self, method: &str, params: Value) -> TestResult<Value> {
        self.start_call(method, params).await?.wait().await
    }

    pub async fn call_result(&self, method: &str, params: Value) -> TestResult<Value> {
        let frame = self.call(method, params).await?;
        frame
            .get("result")
            .cloned()
            .ok_or_else(|| format!("expected result for {method}, got {frame}").into())
    }

    pub async fn initialize(&self) -> TestResult<Value> {
        self.initialize_with(json!(1), json!({})).await
    }

    pub async fn initialize_with(&self, version: Value, capabilities: Value) -> TestResult<Value> {
        self.call(
            "initialize",
            json!({"protocolVersion": version, "clientCapabilities": capabilities}),
        )
        .await
    }

    pub async fn new_session(&self, cwd: &str) -> TestResult<Value> {
        self.new_session_with(json!({"cwd": cwd, "mcpServers": []}))
            .await
    }

    pub async fn new_session_with(&self, params: Value) -> TestResult<Value> {
        self.call_result("session/new", params).await
    }

    pub fn raw_lines(&self) -> Vec<String> {
        lock(&self.shared.raw_lines).clone()
    }

    pub fn notifications(&self) -> Vec<Value> {
        lock(&self.shared.notifications).clone()
    }

    pub fn session_updates(&self, session_id: &str) -> Vec<Value> {
        lock(&self.shared.notifications)
            .iter()
            .filter(|frame| {
                frame.get("method").and_then(Value::as_str) == Some("session/update")
                    && frame.pointer("/params/sessionId").and_then(Value::as_str)
                        == Some(session_id)
            })
            .filter_map(|frame| frame.pointer("/params/update").cloned())
            .collect()
    }

    pub fn agent_requests(&self, method: &str) -> Vec<Value> {
        lock(&self.shared.notifications)
            .iter()
            .filter(|frame| {
                frame.get("method").and_then(Value::as_str) == Some(method)
                    && frame.get("id").is_some()
            })
            .cloned()
            .collect()
    }

    pub fn cancel_request_notifications(&self) -> Vec<Value> {
        lock(&self.shared.notifications)
            .iter()
            .filter(|frame| frame.get("method").and_then(Value::as_str) == Some("$/cancel_request"))
            .cloned()
            .collect()
    }

    /// How many `$/cancel_request` notifications name this request id.
    pub fn cancels_of(&self, request_id: &Value) -> usize {
        self.cancel_request_notifications()
            .iter()
            .filter(|note| note.pointer("/params/requestId") == Some(request_id))
            .count()
    }

    pub async fn close_write(&self) -> TestResult<()> {
        self.shared.writer.lock().await.shutdown().await?;
        Ok(())
    }

    pub async fn join_server(&self) -> TestResult<agent_client_protocol::Result<()>> {
        self.join_server_within(FRAME_TIMEOUT).await
    }

    /// Waits up to `bound` for the server to end after its input has ended.
    pub async fn join_server_within(
        &self,
        bound: Duration,
    ) -> TestResult<agent_client_protocol::Result<()>> {
        let task = self.shared.server_task.lock().await.take();
        let Some(mut task) = task else {
            return Ok(Ok(()));
        };
        match tokio::time::timeout(bound, &mut task).await {
            Ok(joined) => joined.map_err(|err| format!("server task panicked: {err}").into()),
            Err(_) => {
                task.abort();
                Err(format!("server did not stop within {bound:?} after EOF").into())
            }
        }
    }

    pub async fn shutdown_and_join(&self) -> TestResult<agent_client_protocol::Result<()>> {
        self.close_write().await?;
        self.join_server().await
    }

    /// Ends the input while work that Claude Code started itself does not stop. The server then waits out its stop
    /// window, so the end comes no earlier than `STOP_WINDOW` and no later than that plus `FRAME_TIMEOUT`.
    pub async fn shutdown_with_work_that_does_not_stop(
        &self,
    ) -> TestResult<agent_client_protocol::Result<()>> {
        let started = Instant::now();
        self.close_write().await?;
        let joined = self.join_server_within(STOP_WINDOW + FRAME_TIMEOUT).await?;
        let waited = started.elapsed();
        if waited < STOP_WINDOW {
            return Err(format!(
                "the server ended after {waited:?}, before its stop window of {STOP_WINDOW:?} had passed"
            )
            .into());
        }
        Ok(joined)
    }
}
