//! A running `HookReceiver` whose permission requests end up in a mock client.

use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionId;
use evomix_host::acp::{
    HookEventStream, HookReceiver, HookReceiverConfig, PermissionChannel, ToolHandle,
    hook_event_channel,
};
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::{HttpReply, post_url};
use crate::mock::{MockPermissionChannel, ReceivedPermission, selected};
use crate::mock_session::lock;
use crate::permission_hook::PostedHook;

/// Room for more hook events than any test leaves unread.
pub(crate) const AMPLE_QUEUE: usize = 1024;

/// An expiry that no test reaches.
pub(crate) const LONG_EXPIRY: Duration = Duration::from_secs(1800);

pub(crate) struct ReceiverSetup {
    pub(crate) receiver: HookReceiver,
    pub(crate) mock: Arc<MockPermissionChannel>,
    pub(crate) tools: ToolHandle,
    pub(crate) events: HookEventStream,
}

pub(crate) fn receiver_config(session_id: &str, approval_expiry: Duration) -> HookReceiverConfig {
    HookReceiverConfig {
        session_id: SessionId::new(session_id),
        approval_expiry,
        pairing_wait: Duration::from_millis(50),
        ..Default::default()
    }
}

impl ReceiverSetup {
    pub(crate) async fn start(session_id: &str, approval_expiry: Duration) -> TestResult<Self> {
        let config = receiver_config(session_id, approval_expiry);
        Self::start_with(MockPermissionChannel::new(), config, AMPLE_QUEUE).await
    }

    pub(crate) async fn start_with(
        mock: Arc<MockPermissionChannel>,
        config: HookReceiverConfig,
        queue_capacity: usize,
    ) -> TestResult<Self> {
        // Production hands one pairing wait to both the receiver and the tool handle.
        let tools = ToolHandle::new(
            config.session_id.clone(),
            mock.updates_sender(),
            config.pairing_wait,
        );
        let (event_tx, events) = hook_event_channel(queue_capacity);
        let receiver = HookReceiver::start(
            config,
            mock.clone() as Arc<dyn PermissionChannel>,
            tools.clone(),
            event_tx,
        )
        .await?;
        Ok(Self {
            receiver,
            mock,
            tools,
            events,
        })
    }

    pub(crate) async fn post(&self, event: &str, body: &Value) -> TestResult<HttpReply> {
        post_url(&self.receiver.hook_url(event), body).await
    }

    pub(crate) fn post_permission(
        &self,
        tool: &str,
        input: Value,
        suggestions: Value,
    ) -> PostedHook {
        let url = self.receiver.hook_url("PermissionRequest");
        PostedHook::post(url, permission_body(tool, input, suggestions))
    }

    pub(crate) fn post_bash_permission(&self, input: Value) -> PostedHook {
        self.post_permission("Bash", input, json!([]))
    }

    /// Answers as a client does whose user picked an option without giving a reason.
    pub(crate) fn select_option(&self, received: &ReceivedPermission, option_id: &str) {
        self.mock.answer(&received.id, selected(option_id, None));
    }

    /// Ids of the tools for which the client received a `tool_call_update` with `status`.
    pub(crate) fn tools_updated_to(&self, status: &str) -> Vec<String> {
        lock(&self.mock.updates)
            .iter()
            .filter_map(|update| serde_json::to_value(update).ok())
            .filter(|update| {
                update["sessionUpdate"] == json!("tool_call_update")
                    && update["status"] == json!(status)
            })
            .filter_map(|update| update["toolCallId"].as_str().map(str::to_owned))
            .collect()
    }

    /// Whether the client was told that some tool started to run, which a denied tool never does.
    pub(crate) fn any_tool_ran(&self) -> bool {
        self.mock
            .order_summary()
            .iter()
            .any(|tag| tag.contains("in_progress"))
    }
}

/// The body that Claude Code posts when `tool` needs a permission.
pub(crate) fn permission_body(tool: &str, input: Value, suggestions: Value) -> Value {
    json!({
        "session_id": "s-live-hook",
        "transcript_path": "/tmp/transcript.jsonl",
        "cwd": "/tmp",
        "permission_mode": "default",
        "hook_event_name": "PermissionRequest",
        "tool_name": tool,
        "tool_input": input,
        "permission_suggestions": suggestions,
    })
}
