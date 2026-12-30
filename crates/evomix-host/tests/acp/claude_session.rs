//! A Claude Code session on a fake `claude`, opened through ACP, with what it showed.

use std::time::Duration;

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{FakeClaude, call, config};
use crate::wire_harness::WireClient;

pub(crate) struct Session {
    pub(crate) fake: FakeClaude,
    pub(crate) client: WireClient,
    pub(crate) id: String,
}

pub(crate) async fn open() -> TestResult<Session> {
    open_with(&[]).await
}

/// Opens a session whose fake `claude` runs with `extra` variables.
pub(crate) async fn open_with(extra: &[(&str, &str)]) -> TestResult<Session> {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver_with(extra), config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    Ok(Session { fake, client, id })
}

impl Session {
    pub(crate) fn prompt_params(&self, text: &str) -> Value {
        json!({"sessionId": self.id, "prompt": [{"type": "text", "text": text}]})
    }

    pub(crate) async fn prompt(&self, text: &str) -> TestResult<Value> {
        call(&self.client, "session/prompt", self.prompt_params(text)).await
    }

    pub(crate) fn updates(&self) -> Vec<Value> {
        self.client.session_updates(&self.id)
    }

    pub(crate) fn texts(&self, kind: &str) -> Vec<String> {
        self.updates()
            .iter()
            .filter(|update| update["sessionUpdate"] == kind)
            .filter_map(|update| update["content"]["text"].as_str().map(str::to_owned))
            .collect()
    }

    pub(crate) fn spoken(&self) -> String {
        self.texts("agent_message_chunk").concat()
    }

    pub(crate) async fn wait_until(
        &self,
        within: Duration,
        condition: impl Fn(&Self) -> bool,
    ) -> TestResult {
        let deadline = tokio::time::Instant::now() + within;
        while !condition(self) {
            if tokio::time::Instant::now() >= deadline {
                return Err("the condition did not hold in time".into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }
}

pub(crate) fn error_kind(reply: &Value) -> Option<&str> {
    reply.pointer("/error/data/kind").and_then(Value::as_str)
}

pub(crate) fn error_message(reply: &Value) -> &str {
    reply
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub(crate) fn new_session(cwd: &str) -> Value {
    json!({"cwd": cwd, "mcpServers": []})
}
