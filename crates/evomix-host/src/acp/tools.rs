use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    SessionId, SessionUpdate, ToolCall, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::acp::driver::DriverError;
use crate::acp::outgoing::UpdateSender;
use crate::acp::pairing::PairingPool;

pub use crate::acp::pairing::canonical_json;
use crate::acp::tool_format::{text_content_blocks, tool_locations};
pub use crate::acp::tool_format::{tool_kind_and_title, tool_response_text};

mod binding;
mod refusal;
mod retirement;
#[cfg(test)]
mod tests;

struct TrackedTool {
    status: ToolCallStatus,
    /// The prompt id of the hook or transcript row that announced the call; `None` until one names it.
    prompt_id: Option<String>,
    /// Ends the question that waits on this call: sending on it, or dropping it, ends the wait.
    ended: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
struct ToolStates {
    tools: HashMap<String, TrackedTool>,
    order: Vec<String>,
    aliases: HashMap<String, String>,
    /// Turn-end hooks applied so far; a turn that sees none ended without one.
    turn_ends: u64,
    /// Set when the client cancels, so the calls a turn end closes say `Cancelled`.
    cancel_requested: bool,
    /// Questions that wait on a subagent's call: the agent id, the tool use id, and the sender that ends the wait.
    subagent_waits: Vec<(String, String, oneshot::Sender<()>)>,
}

struct TrackerInner {
    session_id: SessionId,
    updates: UpdateSender,
    pool: PairingPool,
    pairing_wait: Duration,
    states: Mutex<ToolStates>,
    /// Held from a status change until its update is queued, and by a flush, so a flush never passes a status that is not queued yet.
    order: tokio::sync::Mutex<()>,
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
                order: tokio::sync::Mutex::new(()),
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

    /// Keeps an unfinished subagent call, so the subagent's permission request pairs with the call's own id.
    pub(crate) fn record_subagent_pre_tool(
        &self,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
        tool_use_id: &str,
    ) {
        self.inner
            .pool
            .record_subagent_pre_tool(agent_id, tool_name, input, tool_use_id);
    }

    /// The subagent call a permission request belongs to, waiting briefly for its `PreToolUse` to arrive.
    pub(crate) async fn pair_subagent_call(
        &self,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
    ) -> Option<String> {
        self.inner
            .pool
            .pair_subagent_call(agent_id, tool_name, input, self.inner.pairing_wait)
            .await
    }

    /// The wait that ends with the call: it resolves at once when the call has already ended.
    pub(crate) fn watch_call_end(&self, raw_id: &str) -> oneshot::Receiver<()> {
        let (ended, receiver) = oneshot::channel();
        let mut guard = lock_states(&self.inner);
        let states = &mut *guard;
        if let Some(canonical) = states.aliases.get(raw_id)
            && let Some(tool) = states.tools.get_mut(canonical)
            && matches!(
                tool.status,
                ToolCallStatus::Pending | ToolCallStatus::InProgress
            )
        {
            tool.ended = Some(ended);
        }
        receiver
    }

    /// The wait that ends with a subagent's call or with the subagent; it resolves at once when the call has ended.
    pub(crate) fn watch_subagent_call_end(
        &self,
        agent_id: &str,
        tool_use_id: &str,
    ) -> oneshot::Receiver<()> {
        let (ended, receiver) = oneshot::channel();
        let mut guard = lock_states(&self.inner);
        if !self.inner.pool.is_ended(tool_use_id) {
            guard
                .subagent_waits
                .push((agent_id.to_owned(), tool_use_id.to_owned(), ended));
        }
        receiver
    }

    pub(crate) fn end_subagent_call(&self, tool_use_id: &str) {
        self.inner.pool.end_subagent_call(tool_use_id);
        self.inner.pool.mark_ended(tool_use_id);
        // Removing a wait drops its sender, which ends the question that waits on the call.
        lock_states(&self.inner)
            .subagent_waits
            .retain(|(_, id, _)| id != tool_use_id);
    }

    pub(crate) fn forget_subagent(&self, agent_id: &str) {
        self.inner.pool.forget_subagent(agent_id);
        lock_states(&self.inner)
            .subagent_waits
            .retain(|(agent, _, _)| agent != agent_id);
    }

    /// Records a `PreToolUse` hook and announces `tool_call` (`pending`) once per `tool_use_id`.
    pub async fn record_pre_tool(
        &self,
        hook_session_id: &str,
        tool_use_id: &str,
        tool_name: &str,
        input: &Value,
    ) {
        self.record_pre_tool_for_prompt(hook_session_id, tool_use_id, tool_name, input, None)
            .await;
    }

    /// Like `record_pre_tool`, and keeps the prompt id, so the turn end of that prompt closes the call.
    pub(crate) async fn record_pre_tool_for_prompt(
        &self,
        hook_session_id: &str,
        tool_use_id: &str,
        tool_name: &str,
        input: &Value,
        prompt_id: Option<&str>,
    ) {
        self.inner
            .pool
            .record_pre_tool(hook_session_id, tool_name, input, tool_use_id);
        if let Err(error) = self
            .announce_if_new(tool_use_id, tool_name, input, prompt_id)
            .await
        {
            tracing::warn!(%error, "tool call from a pre-tool hook was not announced");
        }
    }

    fn reserve_tool(
        &self,
        canonical: &str,
        tool_name: &str,
        input: &Value,
        status: ToolCallStatus,
        prompt_id: Option<&str>,
    ) -> Option<ToolCall> {
        let mut states = lock_states(&self.inner);
        if states.tools.contains_key(canonical) || self.inner.pool.is_retired(canonical) {
            return None;
        }
        let (kind, title) = tool_kind_and_title(tool_name, input);
        states.tools.insert(
            canonical.to_owned(),
            TrackedTool {
                status: ToolCallStatus::Pending,
                prompt_id: prompt_id.map(str::to_owned),
                ended: None,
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
        prompt_id: Option<&str>,
    ) -> Result<bool, DriverError> {
        let _order = self.inner.order.lock().await;
        match self.reserve_tool(
            canonical,
            tool_name,
            input,
            ToolCallStatus::Pending,
            prompt_id,
        ) {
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
        let _order = self.inner.order.lock().await;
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
        let _order = self.inner.order.lock().await;
        self.complete_tool_locked(raw_id, failed, content_text, raw_output)
            .await
    }

    /// `complete_tool` for a caller that already holds the order lock.
    async fn complete_tool_locked(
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
            // Dropping the sender ends the question that waits on this call.
            drop(tool.ended.take());
            self.inner.pool.mark_ended(raw_id);
            id
        };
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
        // Taking the lock waits for every status change in progress, so each one is queued before the barrier.
        drop(self.inner.order.lock().await);
        self.inner.updates.flush().await
    }
}
