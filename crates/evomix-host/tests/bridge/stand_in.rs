//! The stand-in driver of the integration tests. It acts on the outside as Claude Code does: it asks
//! for permissions through the hook of the settings file, ends the turn if the reply says so, and fails
//! a turn with a rate limit when a text asks for it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use agent_client_protocol::v1::schema::{ContentBlock, SessionUpdate};
use evomix_host::acp::{
    BoxFuture, CreatedSession, Driver, DriverError, DriverSession, HookEventStream, LoadedSession,
    SessionSpec, ToolHandle, TurnOutcome, UpdateSender,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// What the permission hook answered, one entry for each question.
pub type Replies = Arc<Mutex<Vec<Value>>>;

#[derive(Default)]
pub struct StandIn {
    pub replies: Replies,
}

impl Driver for StandIn {
    fn create_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        let replies = self.replies.clone();
        Box::pin(async move {
            Ok(CreatedSession {
                session: session(spec, replies),
                meta: None,
            })
        })
    }
    fn load_session(&self, _: SessionSpec) -> BoxFuture<'_, Result<LoadedSession, DriverError>> {
        Box::pin(async { Err(DriverError::general("the bridge does not load sessions")) })
    }
    fn resume_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        self.create_session(spec)
    }
}

fn session(spec: SessionSpec, replies: Replies) -> Box<dyn DriverSession> {
    Box::new(Turns {
        session: spec.session_id.0.to_string(),
        settings_path: spec.settings_path,
        updates: spec.updates,
        replies,
        // The server needs these as long as the session is open.
        _tools: spec.tools,
        _hook_events: spec.hook_events,
    })
}

struct Turns {
    session: String,
    settings_path: PathBuf,
    updates: UpdateSender,
    replies: Replies,
    _tools: ToolHandle,
    _hook_events: HookEventStream,
}

impl DriverSession for Turns {
    fn prompt(&self, prompt: Vec<ContentBlock>) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        let words = prompt_text(&prompt);
        Box::pin(async move { self.turn(&words).await })
    }
    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }
    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        Box::pin(async { Ok(()) })
    }
}

impl Turns {
    /// "fail" is a turn with a rate limit, and a JSON object is the body of the permission hook that
    /// Claude Code posts. Any other text is answered, after a permission, and with a tool that runs.
    async fn turn(&self, words: &str) -> Result<TurnOutcome, DriverError> {
        self.updates.message_taken().await?;
        if words == "fail" {
            return Err(DriverError::rate_limit("API Error: Rate limit reached"));
        }
        if let Ok(hook) = serde_json::from_str(words) {
            let reply = self.ask(hook).await?;
            let is_over = reply.pointer("/hookSpecificOutput/decision/interrupt");
            return Ok(if is_over == Some(&json!(true)) {
                TurnOutcome::refusal()
            } else {
                TurnOutcome::end_turn()
            });
        }
        let looking = json!({"sessionUpdate": "agent_message_chunk", "messageId": "m1",
            "content": {"type": "text", "text": "Looking."}});
        self.update(looking).await?;
        let hook = json!({"cwd": "/work/client", "tool_name": "Bash",
            "tool_input": {"command": "rm -rf /tmp/x"}, "permission_suggestions": []});
        self.ask(hook).await?;
        let call = json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "List files",
            "name": "Bash", "kind": "execute", "status": "pending", "rawInput": {"command": "ls"}});
        self.update(call).await?;
        let done = json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1",
            "status": "completed", "content": [{"type": "content",
            "content": {"type": "text", "text": "a.txt"}}]});
        self.update(done).await?;
        Ok(TurnOutcome::end_turn())
    }
    /// Waits until somebody has decided, and returns the reply of the hook.
    async fn ask(&self, mut hook: Value) -> Result<Value, DriverError> {
        hook["session_id"] = json!(self.session);
        let reply = post(&hook_url(&self.settings_path)?, &hook).await?;
        self.replies
            .lock()
            .map_err(|_| DriverError::general("the replies are poisoned"))?
            .push(reply.clone());
        Ok(reply)
    }
    async fn update(&self, value: Value) -> Result<(), DriverError> {
        let update: SessionUpdate = serde_json::from_value(value).map_err(general)?;
        self.updates.send(update).await
    }
}

fn prompt_text(blocks: &[ContentBlock]) -> String {
    let texts = blocks.iter().filter_map(|block| match block {
        ContentBlock::Text(text) => Some(text.text.as_str()),
        _ => None,
    });
    texts.collect()
}

fn hook_url(settings: &Path) -> Result<String, DriverError> {
    let text = std::fs::read_to_string(settings).map_err(general)?;
    let settings: Value = serde_json::from_str(&text).map_err(general)?;
    let url = settings.pointer("/hooks/PermissionRequest/0/hooks/0/url");
    url.and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| DriverError::general("the hook url is missing"))
}

/// Posts the body the way Claude Code does, and reads the answer of the hook.
async fn post(url: &str, body: &Value) -> Result<Value, DriverError> {
    let rest = url.strip_prefix("http://").unwrap_or_default();
    let (address, path) = rest.split_once('/').unwrap_or_default();
    let payload = body.to_string();
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let mut stream = TcpStream::connect(address).await.map_err(general)?;
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(general)?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.map_err(general)?;
    let (_, reply) = raw.split_once("\r\n\r\n").unwrap_or_default();
    serde_json::from_str(reply).map_err(general)
}

fn general(error: impl std::fmt::Display) -> DriverError {
    DriverError::general(error.to_string())
}
