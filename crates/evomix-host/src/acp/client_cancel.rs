//! Client cancellations of this agent's outgoing permission requests, matched by JSON-RPC id.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_client_protocol::v1::schema::RequestId;
use serde_json::Value;
use tokio::sync::Notify;

use crate::acp::permission_flow::lock;

/// The JSON form of a request id, which is the form the wire carries.
pub(crate) fn id_value(id: &RequestId) -> Value {
    match id {
        RequestId::Null => Value::Null,
        RequestId::Number(number) => Value::from(*number),
        RequestId::Str(text) => Value::String(text.clone()),
    }
}

/// Permission requests still awaiting an answer, keyed by the JSON form of their id.
#[derive(Default)]
pub(crate) struct ClientCancels {
    waiting: Mutex<HashMap<String, Arc<Notify>>>,
}

impl ClientCancels {
    /// Sends a request and registers its id before the lock is released, so a cancel cannot overtake the registration.
    pub(crate) fn send_registered<T>(
        self: &Arc<Self>,
        send: impl FnOnce() -> (Value, T),
    ) -> (T, CancelRegistration) {
        let mut waiting = lock(&self.waiting);
        let (request_id, sent) = send();
        let woken = Arc::new(Notify::new());
        waiting.insert(request_id.to_string(), woken.clone());
        drop(waiting);
        let registration = CancelRegistration {
            cancels: self.clone(),
            request_id,
            woken,
        };
        (sent, registration)
    }

    /// Wakes the waiting request with this id, and returns false when no request waits under it.
    pub(crate) fn cancel(&self, request_id: &Value) -> bool {
        let removed = lock(&self.waiting).remove(&request_id.to_string());
        match removed {
            Some(woken) => {
                woken.notify_one();
                true
            }
            None => false,
        }
    }
}

/// Keeps one request registered while it waits; dropping it forgets the id.
pub(crate) struct CancelRegistration {
    cancels: Arc<ClientCancels>,
    request_id: Value,
    woken: Arc<Notify>,
}

impl CancelRegistration {
    pub(crate) fn request_id(&self) -> &Value {
        &self.request_id
    }

    /// Completes once the client cancels this request.
    pub(crate) async fn cancelled(&self) {
        self.woken.notified().await;
    }
}

impl Drop for CancelRegistration {
    fn drop(&mut self) {
        lock(&self.cancels.waiting).remove(&self.request_id.to_string());
    }
}
