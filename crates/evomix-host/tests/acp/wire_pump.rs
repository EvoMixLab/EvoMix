//! Background reader of a `WireClient`.
//!
//! One task records every raw byte line in `raw_lines` before routing, correlates responses to
//! waiting callers via oneshot channels (so concurrent `session/prompt`, cancel and permission
//! replies never serialize behind one mutex), and records notifications.

use std::collections::HashMap;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::TestResult;

/// Answers every permission request in place of a user.
pub(crate) type AutoPermission = Arc<dyn Fn(&Value) -> Value + Send + Sync>;

pub(crate) struct Shared {
    pub(crate) writer: AsyncMutex<WriteHalf<DuplexStream>>,
    pub(crate) pending: Mutex<HashMap<String, oneshot::Sender<Value>>>,
    pub(crate) raw_lines: Mutex<Vec<String>>,
    pub(crate) notifications: Mutex<Vec<Value>>,
    pub(crate) perm_rx: AsyncMutex<mpsc::UnboundedReceiver<Value>>,
    pub(crate) auto_permission: Mutex<Option<AutoPermission>>,
    pub(crate) server_task: AsyncMutex<Option<JoinHandle<agent_client_protocol::Result<()>>>>,
    pub(crate) next_id: AtomicI64,
    /// While it is `false`, the client takes nothing from the server, as over a slow connection.
    pub(crate) reads: watch::Sender<bool>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) async fn write_line(
    writer: &AsyncMutex<WriteHalf<DuplexStream>>,
    line: &[u8],
) -> TestResult<()> {
    let mut guard = writer.lock().await;
    guard.write_all(line).await?;
    guard.write_all(b"\n").await?;
    guard.flush().await?;
    Ok(())
}

pub(crate) fn spawn_pump(
    mut line_stream: Lines<BufReader<ReadHalf<DuplexStream>>>,
    shared: Arc<Shared>,
    perm_tx: mpsc::UnboundedSender<Value>,
) {
    let mut reads = shared.reads.subscribe();
    tokio::spawn(async move {
        while reads.wait_for(|reads| *reads).await.is_ok() {
            let Ok(Some(line)) = line_stream.next_line().await else {
                break;
            };
            let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                lock(&shared.raw_lines).push(format!("INVALID_JSON: {line}"));
                break;
            };
            lock(&shared.raw_lines).push(line);
            route_frame(&shared, &perm_tx, parsed).await;
        }
    });
}

async fn route_frame(shared: &Shared, perm_tx: &mpsc::UnboundedSender<Value>, parsed: Value) {
    let has_id = parsed.get("id").is_some();
    let method = parsed.get("method").and_then(Value::as_str);
    if method == Some("session/request_permission") && has_id {
        let auto = lock(&shared.auto_permission).clone();
        if let Some(responder) = auto {
            let result = responder(&parsed["params"]);
            let reply = json!({"jsonrpc": "2.0", "id": parsed["id"], "result": result});
            if let Ok(bytes) = serde_json::to_vec(&reply) {
                let _ = write_line(&shared.writer, &bytes).await;
            }
        } else {
            let _ = perm_tx.send(parsed);
        }
        return;
    }
    if has_id && (parsed.get("result").is_some() || parsed.get("error").is_some()) {
        let key = parsed["id"].to_string();
        if let Some(sender) = lock(&shared.pending).remove(&key) {
            let _ = sender.send(parsed);
        } else {
            lock(&shared.notifications).push(parsed);
        }
        return;
    }
    lock(&shared.notifications).push(parsed);
}
