use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    RequestId, RequestPermissionRequest, RequestPermissionResponse,
};
use agent_client_protocol::{Client, Error as AcpError};
use serde_json::Value;

use crate::acp::driver::BoxFuture;
use crate::acp::permissions::{PermissionChannel, PermissionRequestHandle};

pub(crate) struct AcpPermissionChannel {
    connection: ConnectionTo<Client>,
}

impl AcpPermissionChannel {
    pub(crate) fn new(connection: ConnectionTo<Client>) -> Self {
        Self { connection }
    }
}

impl PermissionChannel for AcpPermissionChannel {
    fn send_permission_request(
        &self,
        request: RequestPermissionRequest,
    ) -> PermissionRequestHandle<RequestPermissionResponse> {
        let sent = self.connection.send_request(request);
        let request_id = serde_json::to_value(sent.id()).unwrap_or(Value::Null);
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let result = sent.block_task().await;
            let _ = sender.send(result);
        });
        let response: BoxFuture<'static, Result<RequestPermissionResponse, AcpError>> =
            Box::pin(async move {
                receiver
                    .await
                    .unwrap_or_else(|_| Err(AcpError::request_cancelled()))
            });
        PermissionRequestHandle {
            request_id,
            response,
        }
    }

    fn cancel_request(&self, request_id: &Value) {
        if let Ok(id) = serde_json::from_value::<RequestId>(request_id.clone()) {
            let _ = self.connection.send_cancel_request(id);
        }
    }
}
