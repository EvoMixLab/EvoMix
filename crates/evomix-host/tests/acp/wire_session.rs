//! A wire client with an open session, which is where most wire tests start.

use std::sync::Arc;

use evomix_host::acp::AcpServerConfig;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::permission_hook::PostedHook;
use crate::wire_harness::{PendingResponse, WireClient, fast_config};

pub(crate) struct WireSession {
    pub(crate) client: WireClient,
    pub(crate) id: String,
    pub(crate) record: Arc<MockSessionRecord>,
}

impl WireSession {
    pub(crate) async fn start(driver: Arc<MockDriver>) -> TestResult<Self> {
        Self::start_with(driver, fast_config()).await
    }

    pub(crate) async fn start_with(
        driver: Arc<MockDriver>,
        config: AcpServerConfig,
    ) -> TestResult<Self> {
        let client = WireClient::start_with(driver.clone(), config);
        client.initialize().await?;
        Self::open_first(client, &driver).await
    }

    /// Opens a session for a client that can show forms and pages.
    pub(crate) async fn with_forms(config: AcpServerConfig) -> TestResult<Self> {
        let capabilities = json!({"elicitation": {"form": {}, "url": {}}});
        Self::with_capabilities(MockDriver::new(), config, capabilities).await
    }

    pub(crate) async fn with_capabilities(
        driver: Arc<MockDriver>,
        config: AcpServerConfig,
        capabilities: Value,
    ) -> TestResult<Self> {
        let client = WireClient::start_with(driver.clone(), config);
        client.initialize_with(json!(1), capabilities).await?;
        Self::open_first(client, &driver).await
    }

    /// Opens the first session of a client that has already sent `initialize`.
    pub(crate) async fn open_first(client: WireClient, driver: &MockDriver) -> TestResult<Self> {
        let id = open_session(&client).await?;
        let record = driver.record(0)?;
        Ok(Self { client, id, record })
    }

    pub(crate) async fn prompt(&self, text: &str) -> TestResult<Value> {
        self.client
            .call("session/prompt", text_prompt(&self.id, text))
            .await
    }

    /// Sends a prompt, and returns once the driver has received `prompts_so_far` prompts in total.
    pub(crate) async fn start_prompt(
        &self,
        text: &str,
        prompts_so_far: usize,
    ) -> TestResult<PendingResponse> {
        let pending = self
            .client
            .start_call("session/prompt", text_prompt(&self.id, text))
            .await?;
        eventually(|| self.record.prompt_count() == prompts_so_far).await?;
        Ok(pending)
    }

    pub(crate) async fn cancel(&self) -> TestResult {
        self.client
            .send_notification("session/cancel", json!({"sessionId": self.id}))
            .await
    }

    /// Stops the turn of this prompt in one of the three ways that a client has. Waits for no answer.
    pub(crate) async fn stop(&self, method: &str, prompt: &PendingResponse) -> TestResult {
        match method {
            "session/cancel" => self.cancel().await,
            "session/close" => {
                let params = json!({"sessionId": self.id});
                self.client.start_call(method, params).await.map(drop)
            }
            _ => {
                let params = json!({"requestId": prompt.id()});
                self.client.send_notification(method, params).await
            }
        }
    }

    /// Posts the hook that Claude Code sends when `tool` needs a permission.
    pub(crate) fn post_permission(
        &self,
        tool: &str,
        input: Value,
        suggestions: Value,
    ) -> TestResult<PostedHook> {
        let url = self.record.hook_url("PermissionRequest")?;
        let body = json!({
            "session_id": "s-perm-wire",
            "cwd": "/tmp/client",
            "tool_name": tool,
            "tool_input": input,
            "permission_suggestions": suggestions
        });
        Ok(PostedHook::post(url, body))
    }

    /// Answers a `session/request_permission` request as a client does whose user picked an option.
    pub(crate) async fn select_option(&self, permission: &Value, option_id: &str) -> TestResult {
        let result = json!({"outcome": {"outcome": "selected", "optionId": option_id}});
        self.client.respond(permission["id"].clone(), result).await
    }
}

pub(crate) async fn open_session(client: &WireClient) -> TestResult<String> {
    let session = client.new_session("/tmp").await?;
    session
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "sessionId missing".into())
}

/// Opens a session for a client that asks for every notice of EvoMix, with `config`.
pub(crate) async fn asking_session(
    driver: Arc<MockDriver>,
    config: AcpServerConfig,
) -> TestResult<WireSession> {
    let capabilities = json!({"_meta": {"evomix/problem": true, "evomix/messageTaken": true}});
    WireSession::with_capabilities(driver, config, capabilities).await
}

pub(crate) fn text_prompt(session_id: &str, text: &str) -> Value {
    json!({"sessionId": session_id, "prompt": [{"type": "text", "text": text}]})
}
