//! The notifications of EvoMix's own, and which client receives each of them.

use agent_client_protocol::UntypedMessage;
use agent_client_protocol::v1::schema::{SessionId, StopReason};
use serde_json::json;

use crate::acp::capabilities::ClientNotices;
use crate::acp::driver::DriverError;
use crate::acp::error::{from_driver_error, redact_hook_urls};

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
    /// `_evomix/own_work` with state `started`.
    OwnWorkStarted,
    /// `_evomix/own_work` with state `ended`.
    OwnWorkEnded { end: OwnWorkEnd },
}

/// How the work that Claude Code started itself has ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnWorkEnd {
    /// It ended with this `stopReason`, as a prompt answers.
    Stopped { stop_reason: StopReason },
    /// It failed with this error, which takes the form of the errors of `session/prompt`.
    Failed { error: DriverError },
}

impl Notice {
    pub(crate) fn asked_for(&self, notices: ClientNotices) -> bool {
        match self {
            Self::Problem { .. } | Self::McpServerFailed { .. } => notices.problem,
            Self::MessageTaken => notices.message_taken,
            Self::OwnWorkStarted | Self::OwnWorkEnded { .. } => notices.own_work,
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
            Self::OwnWorkStarted => (
                "_evomix/own_work",
                json!({"sessionId": session_id, "state": "started"}),
            ),
            Self::OwnWorkEnded { end } => ("_evomix/own_work", own_work_ended(session_id, end)?),
        };
        UntypedMessage::new(method, params)
            .map_err(|error| DriverError::general(format!("notice could not be encoded: {error}")))
    }
}

/// The parameters of `_evomix/own_work` with state `ended`: the stop reason, or the error in the
/// form that `session/prompt` answers with.
fn own_work_ended(
    session_id: &SessionId,
    end: OwnWorkEnd,
) -> Result<serde_json::Value, DriverError> {
    match end {
        OwnWorkEnd::Stopped { stop_reason } => {
            let stop_reason = serde_json::to_value(stop_reason).map_err(|error| {
                DriverError::general(format!("the stop reason could not be encoded: {error}"))
            })?;
            Ok(json!({"sessionId": session_id, "state": "ended", "stopReason": stop_reason}))
        }
        OwnWorkEnd::Failed { error } => {
            let mapped = from_driver_error(&error, &session_id.0);
            let error = serde_json::to_value(mapped).map_err(|error| {
                DriverError::general(format!("the error could not be encoded: {error}"))
            })?;
            Ok(json!({"sessionId": session_id, "state": "ended", "error": error}))
        }
    }
}
