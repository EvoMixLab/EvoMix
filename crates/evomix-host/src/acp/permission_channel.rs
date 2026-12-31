use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    RequestId, RequestPermissionRequest, RequestPermissionResponse,
};
use agent_client_protocol::{Client, Error as AcpError};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::acp::outbound_budget::OutboundBudget;
use crate::acp::permissions::{PermissionChannel, PermissionRequestHandle};

pub(crate) struct AcpPermissionChannel {
    connection: ConnectionTo<Client>,
    outbound: OutboundBudget,
}

impl AcpPermissionChannel {
    pub(crate) fn new(connection: ConnectionTo<Client>, outbound: OutboundBudget) -> Self {
        Self {
            connection,
            outbound,
        }
    }
}

impl PermissionChannel for AcpPermissionChannel {
    fn send_permission_request(
        &self,
        request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse> {
        // Not held back by the output budget: a request is one frame, and the hook that asked waits for its answer.
        let sent = self.connection.send_request(request);
        let request_id = id_value(sent.id());
        let (mut sender, receiver) = oneshot::channel();
        tokio::spawn(async move {
            let answer = tokio::select! {
                result = sent.block_task() => Some(result),
                () = sender.closed() => None,
            };
            if let Some(result) = answer
                && sender.send(result).is_err()
            {
                tracing::debug!("permission response arrived after its waiter was dropped");
            }
        });
        PermissionRequestHandle {
            request_id,
            response: Box::pin(await_answer(receiver)),
        }
    }

    fn cancel_request(&self, request_id: &Value) {
        let Ok(id) = serde_json::from_value::<RequestId>(request_id.clone()) else {
            tracing::warn!(
                "permission request id could not be parsed; the request cannot be cancelled"
            );
            return;
        };
        if let Err(error) = self.connection.send_cancel_request(id) {
            self.outbound.close();
            tracing::warn!(%error, "could not cancel the permission request at the client");
        }
    }
}

/// Settles with the client's answer; a sender dropped without one counts as a cancelled request.
async fn await_answer(
    receiver: oneshot::Receiver<Result<RequestPermissionResponse, AcpError>>,
) -> Result<RequestPermissionResponse, AcpError> {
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
