use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    SessionId, SessionUpdate, ToolCall, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
};
use serde_json::Value;

use crate::acp::driver::DriverError;
use crate::acp::outgoing::UpdateSender;
use crate::acp::pairing::PairingPool;

pub use crate::acp::pairing::canonical_json;
use crate::acp::tool_format::{text_content_blocks, tool_locations};
pub use crate::acp::tool_format::{tool_kind_and_title, tool_response_text};

mod binding;
mod refusal;

struct TrackedTool {
    status: ToolCallStatus,
}

#[derive(Default)]
struct ToolStates {
    tools: HashMap<String, TrackedTool>,
    order: Vec<String>,
    aliases: HashMap<String, String>,
}

struct TrackerInner {
    session_id: SessionId,
    updates: UpdateSender,
    pool: PairingPool,
    pairing_wait: Duration,
    states: Mutex<ToolStates>,
    refused: AtomicU64,
}

/// Per-session tool call lifecycle and pairing handle shared with the PTY runtime.
#[derive(Clone)]
pub struct ToolHandle {
    inner: Arc<TrackerInner>,
}

impl std::fmt::Debug for ToolHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ToolHandle")
            .field("session_id", &self.inner.session_id.0)
            .finish()
    }
}

fn lock_states(inner: &TrackerInner) -> MutexGuard<'_, ToolStates> {
    inner
        .states
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl ToolHandle {
    pub fn new(session_id: SessionId, updates: UpdateSender, pairing_wait: Duration) -> Self {
        Self {
            inner: Arc::new(TrackerInner {
                session_id,
                updates,
                pool: PairingPool::new(),
                pairing_wait,
                states: Mutex::new(ToolStates::default()),
                refused: AtomicU64::new(0),
            }),
        }
    }

    /// Synchronous pool insert for a `PreToolUse` id so a later `PermissionRequest` pairs with it; never announces.
    pub fn register_tool_use_id(
        &self,
        hook_session_id: &str,
        tool_name: &str,
        input: &Value,
        tool_use_id: &str,
    ) {
        self.inner
            .pool
            .bind_known_tool(hook_session_id, tool_name, input, tool_use_id);
    }

    /// Records a `PreToolUse` hook and announces `tool_call` (`pending`) once per `tool_use_id`.
    pub async fn record_pre_tool(
        &self,
        hook_session_id: &str,
        tool_use_id: &str,
        tool_name: &str,
        input: &Value,
    ) {
        self.inner
            .pool
            .record_pre_tool(hook_session_id, tool_name, input, tool_use_id);
        if let Err(error) = self.announce_if_new(tool_use_id, tool_name, input).await {
            tracing::warn!(%error, "tool call from a pre-tool hook was not announced");
        }
    }

    fn reserve_tool(
        &self,
        canonical: &str,
        tool_name: &str,
        input: &Value,
        status: ToolCallStatus,
    ) -> Option<ToolCall> {
        let mut states = lock_states(&self.inner);
        if states.tools.contains_key(canonical) {
            return None;
        }
        let (kind, title) = tool_kind_and_title(tool_name, input);
        states.tools.insert(
            canonical.to_owned(),
            TrackedTool {
                status: ToolCallStatus::Pending,
            },
        );
        states.order.push(canonical.to_owned());
        states
            .aliases
            .insert(canonical.to_owned(), canonical.to_owned());
        let mut tool_call = ToolCall::new(canonical.to_owned(), title)
            .name(Some(tool_name.to_owned()))
            .kind(kind)
            .status(status)
            .raw_input(Some(input.clone()));
        let locations = tool_locations(input);
        if !locations.is_empty() {
            tool_call = tool_call.locations(locations);
        }
        Some(tool_call)
    }

    async fn announce_if_new(
        &self,
        canonical: &str,
        tool_name: &str,
        input: &Value,
    ) -> Result<bool, DriverError> {
        match self.reserve_tool(canonical, tool_name, input, ToolCallStatus::Pending) {
            Some(tool_call) => {
                self.inner
                    .updates
                    .send(SessionUpdate::ToolCall(tool_call))
                    .await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn mark_in_progress(&self, raw_id: &str) -> bool {
        let canonical = {
            let mut states = lock_states(&self.inner);
            let Some(id) = states.aliases.get(raw_id).cloned() else {
                return false;
            };
            let Some(tool) = states.tools.get_mut(&id) else {
                return false;
            };
            if tool.status != ToolCallStatus::Pending {
                return false;
            }
            tool.status = ToolCallStatus::InProgress;
            id
        };
        self.emit_status(&canonical, ToolCallStatus::InProgress, None, None)
            .await
            .is_ok()
    }

    /// Completes a tool once; later completions (for example a JSONL `tool_result`) are ignored.
    pub async fn complete_tool(
        &self,
        raw_id: &str,
        failed: bool,
        content_text: &str,
        raw_output: Option<Value>,
    ) -> bool {
        let new_status = if failed {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        };
        let canonical = {
            let mut states = lock_states(&self.inner);
            let Some(id) = states.aliases.get(raw_id).cloned() else {
                return false;
            };
            let Some(tool) = states.tools.get_mut(&id) else {
                return false;
            };
            if matches!(
                tool.status,
                ToolCallStatus::Completed | ToolCallStatus::Failed
            ) {
                return false;
            }
            tool.status = new_status;
            id
        };
        self.inner.pool.mark_ended(raw_id);
        self.emit_status(&canonical, new_status, Some(content_text), raw_output)
            .await
            .is_ok()
    }

    async fn emit_status(
        &self,
        canonical: &str,
        status: ToolCallStatus,
        content_text: Option<&str>,
        raw_output: Option<Value>,
    ) -> Result<(), DriverError> {
        let mut fields = ToolCallUpdateFields::new().status(Some(status));
        if let Some(text) = content_text.filter(|text| !text.is_empty()) {
            fields = fields.content(Some(text_content_blocks(text)));
        }
        if let Some(raw) = raw_output {
            fields = fields.raw_output(Some(raw));
        }
        let update = ToolCallUpdate::new(canonical.to_owned(), fields);
        self.inner
            .updates
            .send(SessionUpdate::ToolCallUpdate(update))
            .await
    }

    /// Waits until queued tool updates reach the outgoing session queue.
    pub async fn flush(&self) -> Result<(), DriverError> {
        self.inner.updates.flush().await
    }

    pub async fn sweep_open(&self, reason: &str) -> usize {
        let (open, raw_ids) = self.fail_open_tools();
        for raw_id in &raw_ids {
            self.inner.pool.mark_ended(raw_id);
        }
        self.inner.pool.forget_ended();
        for canonical in &open {
            if let Err(error) = self
                .emit_status(canonical, ToolCallStatus::Failed, Some(reason), None)
                .await
            {
                tracing::warn!(%error, "failed tool status was not emitted during sweep");
            }
        }
        open.len()
    }

    /// Marks open calls failed; returns their canonical ids and every raw id (hook or JSONL) that maps to them.
    fn fail_open_tools(&self) -> (Vec<String>, Vec<String>) {
        let mut states = lock_states(&self.inner);
        let mut ids = Vec::new();
        let ordered = states.order.clone();
        for canonical in &ordered {
            if let Some(tool) = states.tools.get_mut(canonical)
                && matches!(
                    tool.status,
                    ToolCallStatus::Pending | ToolCallStatus::InProgress
                )
            {
                tool.status = ToolCallStatus::Failed;
                ids.push(canonical.clone());
            }
        }
        let raw_ids: Vec<String> = {
            let failed: HashSet<&str> = ids.iter().map(String::as_str).collect();
            states
                .aliases
                .iter()
                .filter(|(_, canonical)| failed.contains(canonical.as_str()))
                .map(|(raw, _)| raw.clone())
                .collect()
        };
        (ids, raw_ids)
    }
}
