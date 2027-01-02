//! Waits that end a question when the call or the subagent that it asks about ends.

use agent_client_protocol::v1::schema::ToolCallStatus;
use evomix_protocol::Why;
use serde_json::Value;
use tokio::sync::oneshot;

use super::{ToolHandle, lock_states};

impl ToolHandle {
    /// The wait that ends with the call: it resolves at once when the call has already ended.
    pub(crate) fn watch_call_end(&self, raw_id: &str) -> oneshot::Receiver<Why> {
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
    ) -> oneshot::Receiver<Why> {
        let (ended, receiver) = oneshot::channel();
        let mut guard = lock_states(&self.inner);
        if !self.inner.pool.is_ended(tool_use_id) {
            guard
                .subagent_waits
                .push((agent_id.to_owned(), tool_use_id.to_owned(), ended));
        }
        receiver
    }

    /// `result` is what the tool has returned, if it has.
    pub(crate) fn end_subagent_call(
        &self,
        agent_id: &str,
        tool_use_id: &str,
        result: Option<&Value>,
    ) {
        self.inner.pool.end_subagent_call(agent_id, tool_use_id);
        let waits = &mut lock_states(&self.inner).subagent_waits;
        for (_, _, ended) in waits.extract_if(.., |(_, id, _)| id == tool_use_id) {
            // Nobody reads this if the question has been answered.
            let _ = ended.send(why_over(result));
        }
    }

    pub(crate) fn forget_subagent(&self, agent_id: &str) {
        self.inner.pool.forget_subagent(agent_id);
        // Removing a wait drops its sender, which ends the question that waits on the call.
        lock_states(&self.inner)
            .subagent_waits
            .retain(|(agent, _, _)| agent != agent_id);
    }
}

/// Claude Code goes on without an answer if the person has set a time limit for questions in its settings.
pub(super) fn why_over(result: Option<&Value>) -> Why {
    let limit = result.and_then(|result| result.get("afkTimeoutMs"));
    if limit.is_some_and(|limit| !limit.is_null()) {
        Why::Expired
    } else {
        Why::Over
    }
}
