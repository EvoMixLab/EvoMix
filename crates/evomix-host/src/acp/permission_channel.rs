use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelRequestNotification, Meta, RequestId, RequestPermissionRequest, RequestPermissionResponse,
};
use agent_client_protocol::{Client, Error as AcpError, JsonRpcRequest, UntypedMessage};
use evomix_protocol::Why;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::acp::outbound_budget::OutboundBudget;
use crate::acp::permission_flow::lock;
use crate::acp::permissions::{PermissionChannel, PermissionRequestHandle, WHY_META_KEY};

pub(crate) struct AcpPermissionChannel {
    connection: ConnectionTo<Client>,
    outbound: OutboundBudget,
    /// The requests that the client has not answered. Who takes one out sends its only cancel.
    waiting: Arc<Mutex<HashMap<String, RequestId>>>,
}

impl AcpPermissionChannel {
    pub(crate) fn new(connection: ConnectionTo<Client>, outbound: OutboundBudget) -> Self {
        Self {
            connection,
            outbound,
            waiting: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Not held back by the output budget: a request is one frame, and the hook that asked waits for its answer.
    fn send<Request: JsonRpcRequest>(
        &self,
        request: Request,
    ) -> PermissionRequestHandle<Request::Response> {
        let sent = self.connection.send_request(request);
        let request_id = id_value(sent.id());
        let key = request_id.to_string();
        lock(&self.waiting).insert(key.clone(), sent.id().clone());
        let waiting = self.waiting.clone();
        let (sender, receiver) = oneshot::channel();
        // Otherwise the SDK would send a cancel of its own, without a reason, when nobody waits any more.
        let registered = sent.on_receiving_result(async move |result| {
            lock(&waiting).remove(&key);
            if sender.send(result).is_err() {
                tracing::debug!("the answer arrived after its waiter was dropped");
            }
            Ok(())
        });
        if let Err(error) = registered {
            tracing::warn!(%error, "nobody can wait for the answer of the client");
        }
        PermissionRequestHandle {
            request_id,
            response: Box::pin(await_answer(receiver)),
        }
    }
}

impl PermissionChannel for AcpPermissionChannel {
    fn send_permission_request(
        &self,
        request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse> {
        self.send(request)
    }

    fn send_form(&self, params: Value) -> PermissionRequestHandle<Value> {
        self.send(UntypedMessage {
            method: "elicitation/create".to_owned(),
            params,
        })
    }

    fn cancel_request(&self, request_id: &Value, why: Why) {
        // A request that has been answered is no longer waiting, so there is nothing to cancel.
        let Some(id) = lock(&self.waiting).remove(&request_id.to_string()) else {
            return;
        };
        let meta = Meta::from_iter([(WHY_META_KEY.to_owned(), json!(why))]);
        let notification = CancelRequestNotification::new(id).meta(meta);
        if let Err(error) = self.connection.send_notification(notification) {
            self.outbound.close();
            tracing::warn!(%error, "could not cancel the request at the client");
        }
    }
}

/// Settles with the client's answer; a sender dropped without one counts as a cancelled request.
async fn await_answer<Answer>(
    receiver: oneshot::Receiver<Result<Answer, AcpError>>,
) -> Result<Answer, AcpError> {
    receiver
        .await
        .unwrap_or_else(|_| Err(AcpError::request_cancelled()))
}

/// The JSON form of a request id, which is the form the wire carries.
fn id_value(id: &RequestId) -> Value {
    match id {
        RequestId::Null => Value::Null,
        RequestId::Number(number) => Value::from(*number),
        RequestId::Str(text) => Value::String(text.clone()),
    }
}
