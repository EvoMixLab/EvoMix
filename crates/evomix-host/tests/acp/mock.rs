use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::{
    RequestPermissionRequest, RequestPermissionResponse, SessionUpdate, ToolCallStatus,
};
use evomix_host::acp::driver::{BoxFuture, DriverError};
use evomix_host::acp::outgoing::{Notice, UpdateSender, UpdateSink};
use evomix_host::acp::permissions::{PermissionChannel, PermissionRequestHandle};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::TestResult;

#[derive(Debug, Clone)]
pub struct ReceivedPermission {
    pub id: Value,
    pub request: RequestPermissionRequest,
}

fn status_name(status: Option<ToolCallStatus>) -> &'static str {
    match status {
        Some(ToolCallStatus::Pending) => "pending",
        Some(ToolCallStatus::InProgress) => "in_progress",
        Some(ToolCallStatus::Completed) => "completed",
        Some(ToolCallStatus::Failed) => "failed",
        None => "none",
        _ => "other",
    }
}

fn update_tag(update: &SessionUpdate) -> String {
    match update {
        SessionUpdate::ToolCall(tool_call) => {
            format!(
                "tool_call:{}:{}",
                tool_call.tool_call_id.0,
                status_name(Some(tool_call.status))
            )
        }
        SessionUpdate::ToolCallUpdate(tool_update) => {
            format!(
                "tool_update:{}:{}",
                tool_update.tool_call_id.0,
                status_name(tool_update.fields.status)
            )
        }
        other => format!("other:{other:?}"),
    }
}

struct RecordingUpdateSink {
    order_log: Arc<Mutex<Vec<String>>>,
    updates: Arc<Mutex<Vec<SessionUpdate>>>,
    stall_flush: bool,
}

impl UpdateSink for RecordingUpdateSink {
    fn send_update(&self, update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        if let Ok(mut log) = self.order_log.lock() {
            log.push(update_tag(&update));
        }
        if let Ok(mut list) = self.updates.lock() {
            list.push(update);
        }
        Box::pin(async { Ok(()) })
    }

    fn send_notice(&self, _notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async {
            Err(DriverError::general(
                "the recording test sink keeps updates only, so this notice is not recorded",
            ))
        })
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        if self.stall_flush {
            // A client that never takes the announcement keeps the flush waiting, as a full room does.
            return Box::pin(std::future::pending::<Result<(), DriverError>>());
        }
        Box::pin(async { Ok(()) })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The channel that delivers the client's answer to one pending permission request.
type AnswerSlot = watch::Sender<Option<Result<RequestPermissionResponse, AcpError>>>;

/// Scriptable mock `PermissionChannel` for HTTP hook and permission state machine tests.
pub struct MockPermissionChannel {
    pub order_log: Arc<Mutex<Vec<String>>>,
    pub updates: Arc<Mutex<Vec<SessionUpdate>>>,
    pub cancelled: Arc<Mutex<Vec<Value>>>,
    sent: Mutex<Vec<ReceivedPermission>>,
    permissions_out: mpsc::UnboundedSender<ReceivedPermission>,
    permissions_in: tokio::sync::Mutex<mpsc::UnboundedReceiver<ReceivedPermission>>,
    answers: Mutex<HashMap<String, AnswerSlot>>,
    next_id: AtomicI64,
    updates_sender: UpdateSender,
}

impl MockPermissionChannel {
    pub fn new(_supports_form: bool) -> Arc<Self> {
        Self::build(false)
    }

    /// A channel whose client never takes the tool calls, so a question waits for the client's room.
    pub fn with_stalled_room() -> Arc<Self> {
        Self::build(true)
    }

    fn build(stall_flush: bool) -> Arc<Self> {
        let order_log = Arc::new(Mutex::new(Vec::new()));
        let updates = Arc::new(Mutex::new(Vec::new()));
        let updates_sender = UpdateSender::new(RecordingUpdateSink {
            order_log: order_log.clone(),
            updates: updates.clone(),
            stall_flush,
        });
        let (permissions_out, permissions_in) = mpsc::unbounded_channel();
        Arc::new(Self {
            order_log,
            updates,
            cancelled: Arc::new(Mutex::new(Vec::new())),
            sent: Mutex::new(Vec::new()),
            permissions_out,
            permissions_in: tokio::sync::Mutex::new(permissions_in),
            answers: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            updates_sender,
        })
    }

    pub fn updates_sender(&self) -> UpdateSender {
        self.updates_sender.clone()
    }

    pub fn sent_permissions(&self) -> Vec<ReceivedPermission> {
        lock(&self.sent).clone()
    }

    pub fn cancelled_ids(&self) -> Vec<Value> {
        lock(&self.cancelled).clone()
    }

    pub async fn next_permission(&self) -> TestResult<ReceivedPermission> {
        let mut receiver = self.permissions_in.lock().await;
        tokio::time::timeout(Duration::from_secs(3), receiver.recv())
            .await
            .map_err(|_| "timed out waiting for session/request_permission")?
            .ok_or_else(|| "permission channel closed".into())
    }

    pub fn answer(&self, request_id: &Value, result: Result<RequestPermissionResponse, AcpError>) {
        if let Some(sender) = lock(&self.answers).get(&request_id.to_string()) {
            let _ = sender.send(Some(result));
        }
    }

    pub fn order_summary(&self) -> Vec<String> {
        lock(&self.order_log).clone()
    }
}

impl PermissionChannel for MockPermissionChannel {
    fn send_permission_request(
        &self,
        request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse> {
        let id = json!(self.next_id.fetch_add(1, Ordering::SeqCst));
        let tool_id = request.tool_call.tool_call_id.0.to_string();
        lock(&self.order_log).push(format!("request_permission:{tool_id}"));
        let (sender, receiver) = watch::channel(None);
        lock(&self.answers).insert(id.to_string(), sender);
        let item = ReceivedPermission {
            id: id.clone(),
            request: request.clone(),
        };
        lock(&self.sent).push(item.clone());
        let _ = self.permissions_out.send(item);
        let mut rx = receiver;
        PermissionRequestHandle {
            request_id: id,
            response: Box::pin(async move {
                loop {
                    if let Some(result) = rx.borrow().clone() {
                        return result;
                    }
                    if rx.changed().await.is_err() {
                        return Err(AcpError::request_cancelled());
                    }
                }
            }),
        }
    }

    fn cancel_request(&self, request_id: &Value) {
        lock(&self.cancelled).push(request_id.clone());
    }
}

/// Waits up to two seconds for `condition` to hold without busy-spinning.
pub async fn eventually<F>(condition: F) -> TestResult
where
    F: FnMut() -> bool,
{
    eventually_within(Duration::from_secs(2), condition).await
}

/// Like `eventually`, for work that takes a busy computer longer.
pub async fn eventually_within<F>(max: Duration, mut condition: F) -> TestResult
where
    F: FnMut() -> bool,
{
    tokio::time::timeout(max, async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .map_err(|_| format!("condition did not hold within {} seconds", max.as_secs()).into())
}

pub fn selected(
    option_id: &str,
    reason: Option<&str>,
) -> Result<RequestPermissionResponse, AcpError> {
    let mut meta = serde_json::Map::new();
    if let Some(reason) = reason {
        meta.insert("evomix/reason".into(), json!(reason));
    }
    let response = RequestPermissionResponse::new(
        agent_client_protocol::v1::schema::RequestPermissionOutcome::Selected(
            agent_client_protocol::v1::schema::SelectedPermissionOutcome::new(option_id.to_owned()),
        ),
    )
    .meta(meta);
    Ok(response)
}

pub fn cancelled_outcome() -> Result<RequestPermissionResponse, AcpError> {
    Ok(RequestPermissionResponse::new(
        agent_client_protocol::v1::schema::RequestPermissionOutcome::Cancelled,
    ))
}
