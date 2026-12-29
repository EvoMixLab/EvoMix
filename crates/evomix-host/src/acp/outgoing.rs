use std::sync::Arc;

use agent_client_protocol::UntypedMessage;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{SessionId, SessionUpdate, ToolCall};
use agent_client_protocol::{Client, Result as AcpResult};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::acp::driver::{BoxFuture, DriverError};

/// Sink for ordered `session/update` notifications plus an outgoing flush barrier.
pub trait UpdateSink: Send + Sync {
    fn send_update(&self, update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>>;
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

    pub async fn send(&self, update: SessionUpdate) -> Result<(), DriverError> {
        self.inner.send_update(update).await
    }

    /// Waits until every update sent before this call has been handed to the ACP connection queue.
    pub async fn flush(&self) -> Result<(), DriverError> {
        self.inner.flush_updates().await
    }
}

enum QueueItem {
    Update(Box<SessionUpdate>),
    Barrier(oneshot::Sender<()>),
}

struct ChannelQueueSink {
    sender: mpsc::Sender<QueueItem>,
}

impl UpdateSink for ChannelQueueSink {
    fn send_update(&self, update: SessionUpdate) -> BoxFuture<'_, Result<(), DriverError>> {
        let sender = self.sender.clone();
        Box::pin(async move {
            sender
                .send(QueueItem::Update(Box::new(update)))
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

impl AcpUpdateQueue {
    pub(crate) fn start(
        session_id: SessionId,
        connection: ConnectionTo<Client>,
        capacity: usize,
    ) -> (UpdateSender, JoinHandle<()>) {
        let (sender, receiver) = mpsc::channel(capacity.max(1));
        let handle = tokio::spawn(run_forwarder(session_id, connection, receiver));
        (UpdateSender::new(ChannelQueueSink { sender }), handle)
    }
}

async fn run_forwarder(
    session_id: SessionId,
    connection: ConnectionTo<Client>,
    mut receiver: mpsc::Receiver<QueueItem>,
) {
    while let Some(item) = receiver.recv().await {
        match item {
            QueueItem::Update(update) => send_update_now(&connection, &session_id, update.as_ref()),
            QueueItem::Barrier(done) => {
                let _ = done.send(());
            }
        }
    }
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
            | SessionUpdate::AvailableCommandsUpdate(_)
            | SessionUpdate::UsageUpdate(_)
    )
}

fn send_update_now(
    connection: &ConnectionTo<Client>,
    session_id: &SessionId,
    update: &SessionUpdate,
) {
    if !is_allowed_m1_update(update) {
        return;
    }
    match build_session_notification(session_id, update) {
        Ok(notification) => {
            // A failed enqueue means the client connection already closed; its EOF handler cleans up.
            if let Err(error) = connection.send_notification(notification) {
                tracing::debug!(%error, "session update not sent");
            }
        }
        Err(error) => tracing::warn!(%error, "session update could not be encoded"),
    }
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
mod tests {
    use std::time::Duration;

    use super::*;

    fn tool_update(id: &str) -> SessionUpdate {
        SessionUpdate::ToolCall(ToolCall::new(id.to_owned(), "Run".to_owned()))
    }

    #[tokio::test]
    async fn a_full_channel_makes_the_next_update_wait() -> Result<(), Box<dyn std::error::Error>> {
        let (sender, mut receiver) = mpsc::channel(1);
        let updates = UpdateSender::from_channel(sender);
        updates.send(tool_update("tool-1")).await?;

        let blocked = tokio::time::timeout(
            Duration::from_millis(50),
            updates.send(tool_update("tool-2")),
        )
        .await;
        assert!(blocked.is_err(), "a full channel must hold the next update");

        assert!(receiver.recv().await.is_some());
        Ok(())
    }
}
