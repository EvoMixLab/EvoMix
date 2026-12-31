//! The notifications of EvoMix's own, and which client receives each of them.

use agent_client_protocol::UntypedMessage;
use agent_client_protocol::v1::schema::SessionId;
use serde_json::json;

use crate::acp::capabilities::ClientNotices;
use crate::acp::driver::DriverError;
use crate::acp::error::redact_hook_urls;

pub(crate) const MCP_SERVER_FAILED: &str = "mcp_server_failed";

/// A notification of EvoMix's own. Only a client that asked for it in `initialize` receives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// `_evomix/problem` with the given kind, such as `hook_fault` or `agent_ended`.
    Problem { kind: String, detail: String },
    /// `_evomix/problem` with kind `mcp_server_failed`, which also names the server.
    McpServerFailed { server: String, detail: String },
    /// `_evomix/message_taken`.
    MessageTaken,
}

impl Notice {
    pub(crate) fn asked_for(&self, notices: ClientNotices) -> bool {
        match self {
            Self::Problem { .. } | Self::McpServerFailed { .. } => notices.problem,
            Self::MessageTaken => notices.message_taken,
        }
    }

    pub(crate) fn into_message(
        self,
        session_id: &SessionId,
    ) -> Result<UntypedMessage, DriverError> {
        let (method, params) = match self {
            Self::Problem { kind, detail } => (
                "_evomix/problem",
                json!({"sessionId": session_id, "kind": kind, "detail": redact_hook_urls(&detail)}),
            ),
            Self::McpServerFailed { server, detail } => (
                "_evomix/problem",
                json!({
                    "sessionId": session_id,
                    "kind": MCP_SERVER_FAILED,
                    "server": server,
                    "detail": redact_hook_urls(&detail),
                }),
            ),
            Self::MessageTaken => ("_evomix/message_taken", json!({"sessionId": session_id})),
        };
        UntypedMessage::new(method, params)
            .map_err(|error| DriverError::general(format!("notice could not be encoded: {error}")))
    }
}
