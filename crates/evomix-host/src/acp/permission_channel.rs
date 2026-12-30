use std::sync::Arc;

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    RequestId, RequestPermissionRequest, RequestPermissionResponse,
};
use agent_client_protocol::{Client, Error as AcpError};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::acp::client_cancel::{CancelRegistration, ClientCancels, id_value};
use crate::acp::permissions::{PermissionChannel, PermissionRequestHandle};

pub(crate) struct AcpPermissionChannel {
    connection: ConnectionTo<Client>,
    cancels: Arc<ClientCancels>,
}

impl AcpPermissionChannel {
    pub(crate) fn new(connection: ConnectionTo<Client>, cancels: Arc<ClientCancels>) -> Self {
        Self {
            connection,
            cancels,
        }
    }
}

impl PermissionChannel for AcpPermissionChannel {
    fn send_permission_request(
        &self,
        request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse> {
        let (sent, registration) = self.cancels.send_registered(|| {
            let sent = self.connection.send_request(request);
            (id_value(sent.id()), sent)
        });
        let request_id = registration.request_id().clone();
        let (sender, receiver) = oneshot::channel();
        tokio::spawn(async move {
            let result = sent.block_task().await;
            if sender.send(result).is_err() {
                tracing::debug!("permission response arrived after its waiter was dropped");
            }
        });
        PermissionRequestHandle {
            request_id,
            response: Box::pin(await_answer(receiver, registration)),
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
            tracing::warn!(%error, "could not cancel the permission request at the client");
        }
    }
}

/// Settles as cancelled when the client cancels first; a late answer is dropped with the receiver.
async fn await_answer(
    receiver: oneshot::Receiver<Result<RequestPermissionResponse, AcpError>>,
    registration: CancelRegistration,
) -> Result<RequestPermissionResponse, AcpError> {
    tokio::select! {
        result = receiver => result.unwrap_or_else(|_| Err(AcpError::request_cancelled())),
        () = registration.cancelled() => Err(AcpError::request_cancelled()),
    }
}
