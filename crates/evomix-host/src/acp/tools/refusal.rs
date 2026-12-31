use std::sync::atomic::Ordering;

use agent_client_protocol::v1::schema::{SessionUpdate, ToolCall, ToolCallStatus, ToolKind};

use crate::acp::driver::DriverError;
use crate::acp::tool_format::text_content_blocks;
use crate::acp::tools::ToolHandle;

impl ToolHandle {
    /// Shows a refused permission request as a failed tool call, so the user sees why it was denied.
    pub(crate) async fn announce_refused_permission(
        &self,
        reason: &str,
    ) -> Result<(), DriverError> {
        let number = self.inner.refused.fetch_add(1, Ordering::Relaxed);
        let tool_call = ToolCall::new(
            format!("refused-permission-{number}"),
            "Permission request refused",
        )
        .kind(ToolKind::Other)
        .status(ToolCallStatus::Failed)
        .content(text_content_blocks(reason));
        self.inner
            .updates
            .send(SessionUpdate::ToolCall(tool_call))
            .await
    }
}
