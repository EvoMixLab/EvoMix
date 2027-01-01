use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use agent_client_protocol::UntypedMessage;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{SessionId, SessionUpdate, ToolCall};
use agent_client_protocol::{Client, Result as AcpResult};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::acp::capabilities::ClientNotices;
use crate::acp::driver::{BoxFuture, DriverError};
use crate::acp::outbound_budget::OutboundBudget;

mod notice;
use notice::MCP_SERVER_FAILED;
pub use notice::{Notice, OwnWorkEnd};

/// Whether work that Claude Code started itself runs in a session, as the driver reports it with
/// its notices. A cancel without a prompt reads it, so that the driver hears only when there is
/// work to stop, and once for each run.
#[derive(Debug, Default)]
pub(crate) struct OwnWorkState {
    running: AtomicBool,
    cancel_sent: AtomicBool,
}

impl OwnWorkState {
    fn started(&self) {
        self.cancel_sent.store(false, Ordering::SeqCst);
        self.running.store(true, Ordering::SeqCst);
    }

    fn ended(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    /// Whether this caller is the first to cancel the work that runs now.
    pub(crate) fn take_cancel(&self) -> bool {
        self.running.load(Ordering::SeqCst) && !self.cancel_sent.swap(true, Ordering::SeqCst)
    }
}

/// Sink for ordered `session/update` notifications plus an outgoing flush barrier.
pub trait UpdateSink: Send + Sync {
    fn send_update(&self, update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>>;
    /// Every sink decides what a notice does, including whether the client gets it at all.
    fn send_notice(&self, notice: Notice) -> BoxFuture<'_, Result<(), DriverError>>;
    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>>;
}

/// Cloneable sender of `session/update` notifications for one ACP session.
#[derive(Clone)]
pub struct UpdateSender {
    inner: Arc<dyn UpdateSink>,
}

impl std::fmt::Debug for UpdateSender {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("UpdateSender").finish()
    }
}

struct ChannelUpdateSink {
    sender: mpsc::Sender<SessionUpdate>,
}

impl UpdateSink for ChannelUpdateSink {
    fn send_update(&self, update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async move {
            self.sender
                .send(update)
                .await
                .map_err(|_| DriverError::cancelled("session update receiver dropped"))
        })
    }

    fn send_notice(&self, _notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async {
            Err(DriverError::general(
                "a sender made from a channel passes on updates only, so this notice is not sent",
            ))
        })
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }
}

impl UpdateSender {
    pub fn new(sink: impl UpdateSink + 'static) -> Self {
        Self {
            inner: Arc::new(sink),
        }
    }

    /// Wraps a bounded channel as an immediately-flushed sender; `send` waits while the channel is full.
    pub fn from_channel(sender: mpsc::Sender<SessionUpdate>) -> Self {
        Self::new(ChannelUpdateSink { sender })
    }

    /// Fails for an update outside the verified set or one that cannot be encoded; that update is not sent.
    pub async fn send(&self, update: SessionUpdate) -> Result<(), DriverError> {
        self.inner.send_update(update).await
    }

    /// Waits until every update sent before this call has been handed to the ACP connection queue.
    pub async fn flush(&self) -> Result<(), DriverError> {
        self.inner.flush_updates().await
    }

    /// Reports a problem of the session, such as `hook_fault`, to a client that asked for problems.
    pub async fn problem(&self, kind: &str, detail: impl Into<String>) -> Result<(), DriverError> {
        if kind == MCP_SERVER_FAILED {
            return Err(DriverError::general(
                "a failed MCP server is reported by mcp_server_failed, which names the server",
            ));
        }
        self.inner
            .send_notice(Notice::Problem {
                kind: kind.to_owned(),
                detail: detail.into(),
            })
            .await
    }

    /// Reports an MCP server that did not connect, by its name.
    pub async fn mcp_server_failed(
        &self,
        server: impl Into<String>,
        detail: impl Into<String>,
    ) -> Result<(), DriverError> {
        self.inner
            .send_notice(Notice::McpServerFailed {
                server: server.into(),
                detail: detail.into(),
            })
            .await
    }

    /// Tells the client that Claude Code has taken the message of the prompt.
    pub async fn message_taken(&self) -> Result<(), DriverError> {
        self.inner.send_notice(Notice::MessageTaken).await
    }

    /// Tells the client that work which Claude Code started itself has begun, before its updates.
    pub async fn own_work_started(&self) -> Result<(), DriverError> {
        self.inner.send_notice(Notice::OwnWorkStarted).await
    }

    /// Tells the client how the work that Claude Code started itself has ended, after its updates.
    pub async fn own_work_ended(&self, end: OwnWorkEnd) -> Result<(), DriverError> {
        self.inner.send_notice(Notice::OwnWorkEnded { end }).await
    }
}

/// Encoded bytes of queued updates one session may hold; a producer waits for the client to read before adding more.
const UPDATE_BYTE_BUDGET: usize = 16 * 1024 * 1024;

enum QueueItem {
    /// The permit is released when the forwarder has handed the message to the connection.
    Notification(Box<UntypedMessage>, OwnedSemaphorePermit),
    Barrier(oneshot::Sender<()>),
}

struct ChannelQueueSink {
    session_id: SessionId,
    sender: mpsc::Sender<QueueItem>,
    budget: Arc<Semaphore>,
    notices: ClientNotices,
    own_work: Arc<OwnWorkState>,
}

impl UpdateSink for ChannelQueueSink {
    fn send_update(&self, update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        let session_id = self.session_id.clone();
        let sender = self.sender.clone();
        let budget = Arc::clone(&self.budget);
        Box::pin(async move {
            let notification = encode_update(&session_id, &update)?;
            let charge = charge_encoded(&budget, &update).await?;
            sender
                .send(QueueItem::Notification(Box::new(notification), charge))
                .await
                .map_err(|_| DriverError::cancelled("session update queue closed"))
        })
    }

    fn send_notice(&self, notice: Notice) -> BoxFuture<'_, Result<(), DriverError>> {
        let session_id = self.session_id.clone();
        let sender = self.sender.clone();
        let budget = Arc::clone(&self.budget);
        let asked = notice.asked_for(self.notices);
        let own_work = Arc::clone(&self.own_work);
        Box::pin(async move {
            match &notice {
                Notice::OwnWorkStarted => own_work.started(),
                Notice::OwnWorkEnded { .. } => own_work.ended(),
                _ => {}
            }
            if !asked {
                return Ok(());
            }
            let message = notice.into_message(&session_id)?;
            let charge = charge_encoded(&budget, message.params()).await?;
            sender
                .send(QueueItem::Notification(Box::new(message), charge))
                .await
                .map_err(|_| DriverError::cancelled("session update queue closed"))
        })
    }

    fn flush_updates(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        let sender = self.sender.clone();
        Box::pin(async move {
            let (done_sender, done_receiver) = oneshot::channel();
            sender
                .send(QueueItem::Barrier(done_sender))
                .await
                .map_err(|_| DriverError::cancelled("session update queue closed"))?;
            done_receiver
                .await
                .map_err(|_| DriverError::cancelled("session update forwarder stopped"))
        })
    }
}

/// Single bounded FIFO feeding one session's `session/update` notifications to the ACP writer.
pub(crate) struct AcpUpdateQueue;

/// Lets a queue's forwarder write; a release dropped unopened ends the queue without writing anything.
pub(crate) struct QueueRelease(oneshot::Sender<()>);

impl QueueRelease {
    pub(crate) fn open(self) {
        // A forwarder that has already ended has nothing left to release.
        let _ = self.0.send(());
    }
}

impl AcpUpdateQueue {
    /// Returns the queue and the release that lets its forwarder write; nothing is written before the release opens.
    pub(crate) fn start(
        session_id: SessionId,
        connection: ConnectionTo<Client>,
        capacity: usize,
        outbound: OutboundBudget,
        notices: ClientNotices,
        own_work: Arc<OwnWorkState>,
    ) -> (UpdateSender, JoinHandle<()>, QueueRelease) {
        let (sender, receiver) = mpsc::channel(capacity.max(1));
        let budget = Arc::new(Semaphore::new(UPDATE_BYTE_BUDGET));
        let (release_sender, release) = oneshot::channel();
        let handle = tokio::spawn(run_forwarder(connection, receiver, outbound, release));
        (
            UpdateSender::new(ChannelQueueSink {
                session_id,
                sender,
                budget,
                notices,
                own_work,
            }),
            handle,
            QueueRelease(release_sender),
        )
    }
}

async fn run_forwarder(
    connection: ConnectionTo<Client>,
    mut receiver: mpsc::Receiver<QueueItem>,
    outbound: OutboundBudget,
    release: oneshot::Receiver<()>,
) {
    // A release dropped unopened means the start failed, so the queue is dropped unwritten.
    if release.await.is_err() {
        return;
    }
    while let Some(item) = receiver.recv().await {
        match item {
            QueueItem::Notification(notification, _charge) => {
                if !send_notification_now(&connection, *notification, &outbound).await {
                    tracing::debug!("session update forwarder stopped: transport closed");
                    return;
                }
            }
            QueueItem::Barrier(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// Waits until the encoded size fits the queue budget; a message larger than the budget waits for an empty queue.
async fn charge_encoded<T: Serialize + ?Sized>(
    budget: &Arc<Semaphore>,
    value: &T,
) -> Result<OwnedSemaphorePermit, DriverError> {
    let encoded = serde_json::to_vec(value).map_err(|error| {
        DriverError::general(format!("session update could not be sized: {error}"))
    })?;
    let cost = u32::try_from(encoded.len().min(UPDATE_BYTE_BUDGET))
        .map_err(|_| DriverError::general("session update is too large to queue"))?;
    Arc::clone(budget)
        .acquire_many_owned(cost)
        .await
        .map_err(|_| DriverError::cancelled("session update budget closed"))
}

/// Restricts outgoing updates to the M1 core set so unadvertised/capability-gated variants never hit the wire.
fn is_allowed_m1_update(update: &SessionUpdate) -> bool {
    matches!(
        update,
        SessionUpdate::UserMessageChunk(_)
            | SessionUpdate::AgentMessageChunk(_)
            | SessionUpdate::AgentThoughtChunk(_)
            | SessionUpdate::ToolCall(_)
            | SessionUpdate::ToolCallUpdate(_)
            | SessionUpdate::Plan(_)
    )
}

/// Encodes in the producer's `send`, so a refused or unencodable update is an error the caller sees.
fn encode_update(
    session_id: &SessionId,
    update: &SessionUpdate,
) -> Result<UntypedMessage, DriverError> {
    if !is_allowed_m1_update(update) {
        return Err(DriverError::general(format!(
            "session update `{}` is not passed on: EvoMix sends only the verified update kinds",
            update_kind(update)
        )));
    }
    build_session_notification(session_id, update).map_err(|error| {
        DriverError::general(format!("session update could not be encoded: {error}"))
    })
}

/// The wire name of an update, such as `tool_call`, for refusal messages.
fn update_kind(update: &SessionUpdate) -> String {
    serde_json::to_value(update)
        .ok()
        .and_then(|value| value["sessionUpdate"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Returns `false` once the transport has closed.
async fn send_notification_now(
    connection: &ConnectionTo<Client>,
    notification: UntypedMessage,
    outbound: &OutboundBudget,
) -> bool {
    if !outbound.wait_for_room().await {
        return false;
    }
    let mark = outbound.accepted();
    // A failed enqueue means the client connection already closed; its EOF handler cleans up.
    if let Err(error) = connection.send_notification(notification) {
        outbound.close();
        tracing::debug!(%error, "session update not sent");
        return true;
    }
    // Waiting for the writer to take this frame keeps one update in the SDK queue at a time,
    // so the cap is overshot by at most one frame.
    outbound.wait_past(mark).await
}

fn build_session_notification(
    session_id: &SessionId,
    update: &SessionUpdate,
) -> AcpResult<UntypedMessage> {
    let mut params = serde_json::json!({
        "sessionId": session_id,
        "update": serde_json::to_value(update).map_err(AcpErrorExt::into_acp)?,
    });
    if let SessionUpdate::ToolCall(tool_call) = update
        && let Some(object) = params.get_mut("update").and_then(Value::as_object_mut)
    {
        fill_default_tool_fields(tool_call, object)?;
    }
    UntypedMessage::new("session/update", params)
}

struct AcpErrorExt;

impl AcpErrorExt {
    fn into_acp(error: serde_json::Error) -> agent_client_protocol::Error {
        agent_client_protocol::Error::into_internal_error(error)
    }
}

/// `ToolCall` skips default `pending` and `other` values on serialization; pin them explicitly.
fn fill_default_tool_fields(
    tool_call: &ToolCall,
    object: &mut serde_json::Map<String, Value>,
) -> AcpResult<()> {
    object.insert(
        "status".to_owned(),
        serde_json::to_value(tool_call.status).map_err(AcpErrorExt::into_acp)?,
    );
    object.insert(
        "kind".to_owned(),
        serde_json::to_value(tool_call.kind).map_err(AcpErrorExt::into_acp)?,
    );
    Ok(())
}

#[cfg(test)]
mod tests;
