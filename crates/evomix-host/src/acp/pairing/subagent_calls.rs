//! Unfinished calls of subagents. They pair a subagent's permission request with its own tool use id, so no
//! `tool_call` is announced for them.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use serde_json::Value;

use super::changed_input::closest;
use super::{PairingPool, canonical_json, lock_unpoison};

/// Bounds the calls kept per session; a call past the bound pairs with nothing, so its request gets a `call_` id.
const SUBAGENT_CALL_CAPACITY: usize = 1024;

#[derive(Debug, Default)]
pub(super) struct SubagentCalls {
    calls: VecDeque<SubagentCall>,
    /// The tool use ids that each subagent has ended, so `forget` can release them from the pool's ended set.
    ended_by_agent: HashMap<String, Vec<String>>,
}

#[derive(Debug)]
struct SubagentCall {
    agent_id: String,
    tool_name: String,
    input: String,
    tool_use_id: String,
}

impl SubagentCalls {
    /// Calls stay in arrival order, so the oldest call of a bucket pairs first.
    pub(super) fn record(
        &mut self,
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
            input: canonical_json(input),
            tool_use_id: tool_use_id.to_owned(),
        });
    }

    /// Takes the oldest unfinished call of the same subagent, tool and input.
    pub(super) fn take(
        &mut self,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
    ) -> Option<String> {
        let canonical = canonical_json(input);
        let position = self.calls.iter().position(|call| {
            call.agent_id == agent_id && call.tool_name == tool_name && call.input == canonical
        })?;
        self.calls.remove(position).map(|call| call.tool_use_id)
    }

    /// Takes the unfinished call of the same subagent and tool with the closest input, because a hook can have changed it.
    pub(super) fn take_closest(
        &mut self,
        agent_id: &str,
        tool_name: &str,
        input: &Value,
    ) -> Option<String> {
        let calls = self.calls.iter().enumerate();
        let same = calls
            .filter(|(_, call)| call.agent_id == agent_id && call.tool_name == tool_name)
            .map(|(position, call)| (position, call.input.as_str()));
        let position = closest(input, same)?;
        self.calls.remove(position).map(|call| call.tool_use_id)
    }

    /// A finished call never answers a later permission request, and its subagent remembers that it ended.
    pub(super) fn end(&mut self, agent_id: &str, tool_use_id: &str) {
        self.calls.retain(|call| call.tool_use_id != tool_use_id);
        self.ended_by_agent
            .entry(agent_id.to_owned())
            .or_default()
            .push(tool_use_id.to_owned());
    }

    /// Forgets a subagent's unfinished calls, and returns the tool use ids that it ended.
    pub(super) fn forget(&mut self, agent_id: &str) -> Vec<String> {
        self.calls.retain(|call| call.agent_id != agent_id);
        self.ended_by_agent.remove(agent_id).unwrap_or_default()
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
        lock_unpoison(&self.state)
            .subagents
            .record(agent_id, tool_name, input, tool_use_id);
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
                match subagents.take(agent_id, tool_name, input) {
                    None if waited => subagents.take_closest(agent_id, tool_name, input),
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
        state.subagents.end(agent_id, tool_use_id);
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
    use serde_json::json;

    use super::{PairingPool, SUBAGENT_CALL_CAPACITY, SubagentCalls};

    #[test]
    fn takes_the_oldest_call_of_the_same_subagent_tool_and_input() {
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        calls.record("agent-2", "Bash", &input, "toolu_two");
        calls.record("agent-1", "Bash", &input, "toolu_one");
        assert_eq!(
            calls.take("agent-1", "Bash", &input),
            Some("toolu_one".to_owned())
        );
        assert_eq!(calls.take("agent-1", "Bash", &input), None);
        assert_eq!(
            calls.take("agent-2", "Bash", &input),
            Some("toolu_two".to_owned())
        );
    }

    #[test]
    fn input_matches_whatever_its_key_order() {
        let mut calls = SubagentCalls::default();
        calls.record("agent-1", "Edit", &json!({"a": 1, "b": 2}), "toolu_edit");
        assert_eq!(
            calls.take("agent-1", "Edit", &json!({"b": 2, "a": 1})),
            Some("toolu_edit".to_owned())
        );
    }

    #[test]
    fn an_ended_call_is_no_longer_taken() {
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        calls.record("agent-1", "Bash", &input, "toolu_done");
        calls.end("agent-1", "toolu_done");
        assert_eq!(calls.take("agent-1", "Bash", &input), None);
    }

    #[test]
    fn forgetting_one_subagent_keeps_the_others_calls() {
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        calls.record("agent-1", "Bash", &input, "toolu_one");
        calls.record("agent-2", "Bash", &input, "toolu_two");
        calls.forget("agent-1");
        assert_eq!(calls.take("agent-1", "Bash", &input), None);
        assert_eq!(
            calls.take("agent-2", "Bash", &input),
            Some("toolu_two".to_owned())
        );
    }

    #[test]
    fn the_oldest_call_is_evicted_at_the_capacity() {
        let mut calls = SubagentCalls::default();
        let input = json!({"command": "ls"});
        for number in 0..=SUBAGENT_CALL_CAPACITY {
            calls.record("agent-1", "Bash", &input, &format!("toolu_{number}"));
        }
        assert_eq!(
            calls.take("agent-1", "Bash", &input),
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
}
