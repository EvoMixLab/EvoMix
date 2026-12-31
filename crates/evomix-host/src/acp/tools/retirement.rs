//! Turn-end retirement: fails the calls a turn left open, closes the calls of one ended prompt, and counts turn ends.

use std::collections::HashSet;

use agent_client_protocol::v1::schema::ToolCallStatus;

use super::{ToolHandle, ToolStates, TrackedTool, TrackerInner, lock_states};

impl ToolHandle {
    /// Fails the calls a turn left open, then retires every call of the turn; late hooks for them are refused.
    pub async fn sweep_open(&self, reason: &str) -> usize {
        let _order = self.inner.order.lock().await;
        let open = self.retire_turn();
        self.fail_open(&open, reason).await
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
        let open = retire_calls_of(&self.inner, &mut lock_states(&self.inner), prompt_id);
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

    /// Fails the open calls and retires the whole turn under one lock, so no call can slip in between.
    fn retire_turn(&self) -> Vec<String> {
        let mut guard = lock_states(&self.inner);
        let states = &mut *guard;
        let mut open = Vec::new();
        for canonical in &states.order {
            if let Some(tool) = states.tools.get_mut(canonical)
                && matches!(
                    tool.status,
                    ToolCallStatus::Pending | ToolCallStatus::InProgress
                )
            {
                tool.status = ToolCallStatus::Failed;
                open.push(canonical.clone());
            }
        }
        let mut calls: Vec<(String, String)> = states
            .tools
            .keys()
            .map(|canonical| (canonical.clone(), canonical.clone()))
            .collect();
        calls.extend(
            states
                .aliases
                .iter()
                .map(|(raw, canonical)| (raw.clone(), canonical.clone())),
        );
        states.tools.clear();
        states.order.clear();
        states.aliases.clear();
        self.inner.pool.retire(&calls);
        open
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
        let open = retire_calls_of(&self.inner, &mut guard, prompt_id);
        (open, reason)
    }
}

/// Retires the calls of one prompt, and returns the ones that were still open.
fn retire_calls_of(inner: &TrackerInner, states: &mut ToolStates, prompt_id: &str) -> Vec<String> {
    let owned = calls_of_prompt(states, prompt_id);
    let open = take_open(states, &owned);
    let calls = forget_calls(states, &owned);
    inner.pool.retire(&calls);
    open
}

impl TrackedTool {
    /// A call without a prompt id cannot be told apart from its turn, so any turn end closes it.
    fn belongs_to(&self, prompt_id: &str) -> bool {
        self.prompt_id.as_deref().is_none_or(|id| id == prompt_id)
    }
}

/// The calls of one prompt, in announcement order.
fn calls_of_prompt(states: &ToolStates, prompt_id: &str) -> Vec<String> {
    states
        .order
        .iter()
        .filter(|canonical| {
            states
                .tools
                .get(canonical.as_str())
                .is_some_and(|tool| tool.belongs_to(prompt_id))
        })
        .cloned()
        .collect()
}

/// Removes the given calls from the table and returns the ones that were still open.
fn take_open(states: &mut ToolStates, owned: &[String]) -> Vec<String> {
    let mut open = Vec::new();
    for canonical in owned {
        if let Some(tool) = states.tools.remove(canonical)
            && matches!(
                tool.status,
                ToolCallStatus::Pending | ToolCallStatus::InProgress
            )
        {
            open.push(canonical.clone());
        }
    }
    open
}

/// Forgets the given calls and returns their `(raw id, canonical id)` pairs for the pool.
fn forget_calls(states: &mut ToolStates, owned: &[String]) -> Vec<(String, String)> {
    let retired: HashSet<&str> = owned.iter().map(String::as_str).collect();
    let mut calls: Vec<(String, String)> = owned
        .iter()
        .map(|canonical| (canonical.clone(), canonical.clone()))
        .collect();
    calls.extend(
        states
            .aliases
            .iter()
            .filter(|(_, canonical)| retired.contains(canonical.as_str()))
            .map(|(raw, canonical)| (raw.clone(), canonical.clone())),
    );
    states
        .order
        .retain(|canonical| !retired.contains(canonical.as_str()));
    states
        .aliases
        .retain(|_, canonical| !retired.contains(canonical.as_str()));
    calls
}
