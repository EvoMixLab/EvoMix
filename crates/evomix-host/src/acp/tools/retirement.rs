//! Turn-end retirement: fails the calls a turn left open, closes the calls of one ended prompt, and counts turn ends.

use std::collections::HashSet;
use std::collections::hash_map::Entry;

use agent_client_protocol::v1::schema::ToolCallStatus;

use super::{ToolHandle, ToolStates, TrackedTool, TrackerInner, lock_states};

impl ToolHandle {
    /// Fails every open call and retires all calls; late hooks for them are refused.
    pub async fn sweep_open(&self, reason: &str) -> usize {
        self.sweep_except(&HashSet::new(), reason).await
    }

    /// Like `sweep_open`, but leaves the calls of these turns alone.
    pub(crate) async fn sweep_except(&self, others: &HashSet<String>, reason: &str) -> usize {
        let _order = self.inner.order.lock().await;
        let open = retire_calls(&self.inner, &mut lock_states(&self.inner), |tool| {
            !tool
                .prompt_id
                .as_ref()
                .is_some_and(|id| others.contains(id))
        });
        self.fail_open(&open, reason).await
    }

    /// The turns that have had a call and have not ended.
    pub(crate) fn turns_with_calls(&self) -> HashSet<String> {
        let states = lock_states(&self.inner);
        let calls = states.tools.values();
        calls.filter_map(|tool| tool.prompt_id.clone()).collect()
    }

    /// Closes the open calls of one ended prompt and retires them; calls of other prompts stay open.
    pub(crate) async fn end_prompt_turn(&self, prompt_id: &str) -> usize {
        let _order = self.inner.order.lock().await;
        let (open, reason) = self.retire_prompt(prompt_id);
        self.fail_open(&open, reason).await
    }

    /// Closes the open calls of the turn that a driver answer names, whether or not a turn-end hook came.
    pub(crate) async fn close_answered_prompt(&self, prompt_id: &str, reason: &str) -> usize {
        let _order = self.inner.order.lock().await;
        let open = retire_calls(&self.inner, &mut lock_states(&self.inner), |tool| {
            tool.belongs_to(prompt_id)
        });
        self.fail_open(&open, reason).await
    }

    pub(crate) fn note_cancel(&self) {
        lock_states(&self.inner).cancel_requested = true;
    }

    pub(crate) fn clear_cancel(&self) {
        lock_states(&self.inner).cancel_requested = false;
    }

    /// The number of turn-end hooks applied so far.
    pub(crate) fn turn_ends(&self) -> u64 {
        lock_states(&self.inner).turn_ends
    }

    async fn fail_open(&self, open: &[String], reason: &str) -> usize {
        for canonical in open {
            if let Err(error) = self
                .emit_status(canonical, ToolCallStatus::Failed, Some(reason), None)
                .await
            {
                tracing::warn!(%error, "failed tool status was not emitted at the turn end");
            }
        }
        open.len()
    }

    /// Retires the calls of one prompt under one lock; returns the ones still open and the reason to fail them with.
    fn retire_prompt(&self, prompt_id: &str) -> (Vec<String>, &'static str) {
        let mut guard = lock_states(&self.inner);
        guard.turn_ends += 1;
        let reason = if guard.cancel_requested {
            "Cancelled"
        } else {
            "Not completed"
        };
        let open = retire_calls(&self.inner, &mut guard, |tool| tool.belongs_to(prompt_id));
        (open, reason)
    }
}

/// Retires the calls that `ends` selects, all under one lock, and returns the ones that were still open.
fn retire_calls(
    inner: &TrackerInner,
    states: &mut ToolStates,
    ends: impl Fn(&TrackedTool) -> bool,
) -> Vec<String> {
    let open = take_open(states, ends);
    inner.pool.retire(&forget_calls(states));
    open
}

impl TrackedTool {
    /// A call without a prompt id cannot be told apart from its turn, so any turn end closes it.
    fn belongs_to(&self, prompt_id: &str) -> bool {
        self.prompt_id.as_deref().is_none_or(|id| id == prompt_id)
    }
}

/// Removes the selected calls from the table and returns the ones that were still open, in announcement order.
fn take_open(states: &mut ToolStates, ends: impl Fn(&TrackedTool) -> bool) -> Vec<String> {
    let mut open = Vec::new();
    for canonical in &states.order {
        if let Entry::Occupied(tool) = states.tools.entry(canonical.clone())
            && ends(tool.get())
            && matches!(
                tool.remove().status,
                ToolCallStatus::Pending | ToolCallStatus::InProgress
            )
        {
            open.push(canonical.clone());
        }
    }
    open
}

/// Forgets the calls that have left the table, and returns their `(raw id, canonical id)` pairs for the pool.
fn forget_calls(states: &mut ToolStates) -> Vec<(String, String)> {
    let tools = &states.tools;
    states
        .order
        .retain(|canonical| tools.contains_key(canonical));
    let gone = states
        .aliases
        .extract_if(|_, canonical| !tools.contains_key(canonical));
    gone.collect()
}
