//! Turn-end retirement: fails the calls a turn left open and forgets every call of the turn.

use agent_client_protocol::v1::schema::ToolCallStatus;

use super::{ToolHandle, lock_states};

impl ToolHandle {
    /// Fails the calls a turn left open, then retires every call of the turn; late hooks for them are refused.
    pub async fn sweep_open(&self, reason: &str) -> usize {
        let open = self.retire_turn();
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
}
