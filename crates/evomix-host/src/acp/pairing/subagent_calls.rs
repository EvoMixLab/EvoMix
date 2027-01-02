//! Unfinished calls of subagents. They pair a subagent's permission request with its own tool use id, so no
//! `tool_call` is announced for them.

use std::collections::VecDeque;
use std::collections::hash_map::RandomState;
use std::time::Duration;

use serde_json::Value;

use super::changed_input::closest;
use super::digest::InputDigest;
use super::{PairingPool, lock_unpoison};

/// Bounds the unfinished calls and the ended ids that subagents keep per session. The oldest of each goes first, and
/// a later request for an evicted unfinished call gets a `call_` id of its own.
const SUBAGENT_CALL_CAPACITY: usize = 1024;

#[derive(Debug, Default)]
pub(super) struct SubagentCalls {
    calls: VecDeque<SubagentCall>,
    /// The ids that subagents have ended, oldest first, so `forget` and the capacity release them from the pool's ended set.
    ended: VecDeque<EndedCall>,
}

#[derive(Debug)]
struct EndedCall {
    agent_id: String,
    tool_use_id: String,
}

#[derive(Debug)]
struct SubagentCall {
    agent_id: String,
    tool_name: String,
    input: InputDigest,
    tool_use_id: String,
}

impl SubagentCalls {
    /// Calls stay in arrival order, so the oldest call of a bucket pairs first.
    pub(super) fn record(
        &mut self,
        hasher: &RandomState,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
        tool_use_id: &str,
    ) {
        if self
            .calls
            .iter()
            .any(|call| call.tool_use_id == tool_use_id)
        {
            return;
        }
        if self.calls.len() == SUBAGENT_CALL_CAPACITY {
            self.calls.pop_front();
        }
        self.calls.push_back(SubagentCall {
            agent_id: agent_id.to_owned(),
            tool_name: tool_name.to_owned(),
            input: InputDigest::of(hasher, input),
            tool_use_id: tool_use_id.to_owned(),
        });
    }

    /// Takes the oldest unfinished call of the same subagent, tool and input.
    pub(super) fn take(
        &mut self,
        hasher: &RandomState,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
    ) -> Option<String> {
        let digest = InputDigest::of(hasher, input);
        let position = self.calls.iter().position(|call| {
            call.agent_id == agent_id && call.tool_name == tool_name && call.input == digest
        })?;
        self.calls.remove(position).map(|call| call.tool_use_id)
    }

    /// Takes the unfinished call of the same subagent and tool with the closest input, because a hook can have changed it.
    pub(super) fn take_closest(
        &mut self,
        hasher: &RandomState,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
    ) -> Option<String> {
        let calls = self.calls.iter().enumerate();
        let same = calls
            .filter(|(_, call)| call.agent_id == agent_id && call.tool_name == tool_name)
            .map(|(position, call)| (position, &call.input));
        let position = closest(hasher, input, same)?;
        self.calls.remove(position).map(|call| call.tool_use_id)
    }

    /// A finished call never answers a later permission request, and its subagent remembers that it ended.
    ///
    /// Returns the ids that left the record and that no other remaining entry holds, so the pool can forget them.
    pub(super) fn end(&mut self, agent_id: &str, tool_use_id: &str) -> Vec<String> {
        self.calls.retain(|call| call.tool_use_id != tool_use_id);
        let recorded = self
            .ended
            .iter()
            .any(|ended| ended.agent_id == agent_id && ended.tool_use_id == tool_use_id);
        if recorded {
            return Vec::new();
        }
        self.ended.push_back(EndedCall {
            agent_id: agent_id.to_owned(),
            tool_use_id: tool_use_id.to_owned(),
        });
        let mut left = Vec::new();
        if self.ended.len() > SUBAGENT_CALL_CAPACITY
            && let Some(oldest) = self.ended.pop_front()
        {
            left.push(oldest.tool_use_id);
        }
        self.unheld(left)
    }

    /// Forgets a subagent's unfinished calls and ended ids, and returns the ids that no other subagent still holds.
    pub(super) fn forget(&mut self, agent_id: &str) -> Vec<String> {
        self.calls.retain(|call| call.agent_id != agent_id);
        let mut left = Vec::new();
        self.ended.retain(|ended| {
            if ended.agent_id != agent_id {
                return true;
            }
            left.push(ended.tool_use_id.clone());
            false
        });
        self.unheld(left)
    }

    /// Keeps the ids that no remaining ended call holds.
    fn unheld(&self, tool_use_ids: Vec<String>) -> Vec<String> {
        tool_use_ids
            .into_iter()
            .filter(|tool_use_id| {
                !self
                    .ended
                    .iter()
                    .any(|ended| ended.tool_use_id == *tool_use_id)
            })
            .collect()
    }
}

impl PairingPool {
    /// Keeps an unfinished subagent call under its own id, so its permission request can pair with it.
    pub(crate) fn record_subagent_pre_tool(
        &self,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
        tool_use_id: &str,
    ) {
        if agent_id.is_empty() || tool_use_id.is_empty() {
            return;
        }
        lock_unpoison(&self.state).subagents.record(
            &self.hasher,
            agent_id,
            tool_name,
            input,
            tool_use_id,
        );
        self.changed
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    /// Waits at most `wait` for the subagent call's `PreToolUse`, which may arrive after its permission request.
    pub(crate) async fn pair_subagent_call(
        &self,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
        wait: Duration,
    ) -> Option<String> {
        let mut receiver = self.changed.subscribe();
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let change = receiver.changed();
            let waited = tokio::time::Instant::now() >= deadline;
            let taken = {
                let subagents = &mut lock_unpoison(&self.state).subagents;
                match subagents.take(&self.hasher, agent_id, tool_name, input) {
                    None if waited => {
                        subagents.take_closest(&self.hasher, agent_id, tool_name, input)
                    }
                    exact => exact,
                }
            };
            if taken.is_some() || waited {
                return taken;
            }
            tokio::select! {
                _ = change => {}
                () = tokio::time::sleep_until(deadline) => {}
            }
        }
    }

    pub(crate) fn end_subagent_call(&self, agent_id: &str, tool_use_id: &str) {
        let mut state = lock_unpoison(&self.state);
        for left in state.subagents.end(agent_id, tool_use_id) {
            state.ended.remove(&left);
        }
        state.ended.insert(tool_use_id.to_owned());
    }

    pub(crate) fn forget_subagent(&self, agent_id: &str) {
        let mut state = lock_unpoison(&self.state);
        for tool_use_id in state.subagents.forget(agent_id) {
            state.ended.remove(&tool_use_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::RandomState;

    use serde_json::json;

    use super::{PairingPool, SUBAGENT_CALL_CAPACITY, SubagentCalls};

    #[test]
    fn takes_the_oldest_call_of_the_same_subagent_tool_and_input() {
        let hasher = RandomState::new();
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        calls.record(&hasher, "agent-2", "Bash", &input, "toolu_two");
        calls.record(&hasher, "agent-1", "Bash", &input, "toolu_one");
        assert_eq!(
            calls.take(&hasher, "agent-1", "Bash", &input),
            Some("toolu_one".to_owned())
        );
        assert_eq!(calls.take(&hasher, "agent-1", "Bash", &input), None);
        assert_eq!(
            calls.take(&hasher, "agent-2", "Bash", &input),
            Some("toolu_two".to_owned())
        );
    }

    #[test]
    fn input_matches_whatever_its_key_order() {
        let hasher = RandomState::new();
        let mut calls = SubagentCalls::default();
        calls.record(
            &hasher,
            "agent-1",
            "Edit",
            &json!({"a": 1, "b": 2}),
            "toolu_edit",
        );
        assert_eq!(
            calls.take(&hasher, "agent-1", "Edit", &json!({"b": 2, "a": 1})),
            Some("toolu_edit".to_owned())
        );
    }

    #[test]
    fn a_changed_input_still_finds_the_call_with_the_most_unchanged_fields() {
        let hasher = RandomState::new();
        let mut calls = SubagentCalls::default();
        calls.record(
            &hasher,
            "agent-1",
            "Bash",
            &json!({"command": "ls", "description": "list"}),
            "toolu_edited",
        );
        assert_eq!(
            calls.take_closest(
                &hasher,
                "agent-1",
                "Bash",
                &json!({"command": "ls -la", "description": "list"})
            ),
            Some("toolu_edited".to_owned())
        );
    }

    #[test]
    fn an_ended_call_is_no_longer_taken() {
        let hasher = RandomState::new();
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        calls.record(&hasher, "agent-1", "Bash", &input, "toolu_done");
        calls.end("agent-1", "toolu_done");
        assert_eq!(calls.take(&hasher, "agent-1", "Bash", &input), None);
    }

    #[test]
    fn forgetting_one_subagent_keeps_the_others_calls() {
        let hasher = RandomState::new();
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        calls.record(&hasher, "agent-1", "Bash", &input, "toolu_one");
        calls.record(&hasher, "agent-2", "Bash", &input, "toolu_two");
        calls.forget("agent-1");
        assert_eq!(calls.take(&hasher, "agent-1", "Bash", &input), None);
        assert_eq!(
            calls.take(&hasher, "agent-2", "Bash", &input),
            Some("toolu_two".to_owned())
        );
    }

    #[test]
    fn the_oldest_call_is_evicted_at_the_capacity() {
        let hasher = RandomState::new();
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        for number in 0..=SUBAGENT_CALL_CAPACITY {
            calls.record(
                &hasher,
                "agent-1",
                "Bash",
                &input,
                &format!("toolu_{number}"),
            );
        }
        assert_eq!(
            calls.take(&hasher, "agent-1", "Bash", &input),
            Some("toolu_1".to_owned())
        );
    }

    #[test]
    fn forgetting_a_subagent_releases_the_calls_it_ended() {
        let pool = PairingPool::new();
        pool.end_subagent_call("agent-1", "toolu_one");
        pool.end_subagent_call("agent-2", "toolu_two");
        pool.forget_subagent("agent-1");
        assert!(
            !pool.is_ended("toolu_one"),
            "a stopped subagent leaves no ended call in the pool"
        );
        assert!(
            pool.is_ended("toolu_two"),
            "another subagent keeps its ended call"
        );
        assert_eq!(pool.ended_count(), 1);
    }

    #[test]
    fn the_oldest_ended_call_leaves_the_pool_at_the_capacity() {
        let pool = PairingPool::new();
        for number in 0..=SUBAGENT_CALL_CAPACITY {
            pool.end_subagent_call("agent-1", &format!("toolu_{number}"));
        }
        assert!(
            !pool.is_ended("toolu_0"),
            "the oldest ended call leaves the pool's set, as the oldest open call does"
        );
        assert!(pool.is_ended(&format!("toolu_{SUBAGENT_CALL_CAPACITY}")));
        assert_eq!(pool.ended_count(), SUBAGENT_CALL_CAPACITY);
    }

    #[test]
    fn an_id_that_two_subagents_ended_stays_until_the_second_one_stops() {
        let pool = PairingPool::new();
        pool.end_subagent_call("agent-1", "toolu_shared");
        pool.end_subagent_call("agent-2", "toolu_shared");
        pool.forget_subagent("agent-1");
        assert!(
            pool.is_ended("toolu_shared"),
            "the second subagent still holds the id"
        );
        pool.forget_subagent("agent-2");
        assert!(!pool.is_ended("toolu_shared"));
    }
}
