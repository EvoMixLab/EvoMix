//! One session's pairing ids: queued pre-tool ids, orphans, aliases, ended calls and retired calls.

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::Value;

use super::changed_input::closest;
use super::digest::InputDigest;
use super::subagent_calls::SubagentCalls;
use crate::acp::late_orphans::LateOrphans;
use crate::acp::retired::RetiredIds;

#[derive(Debug, Default)]
pub(super) struct PoolState {
    /// The calls whose `PreToolUse` has come and that no permission request has taken yet, by input digest.
    pub(super) pre_tools: HashMap<String, PendingCalls>,
    pub(super) known_ids: HashSet<String>,
    pub(super) orphans: HashMap<String, VecDeque<String>>,
    pub(super) aliases: HashMap<String, String>,
    pub(super) ended: HashSet<String>,
    pub(super) retired: RetiredIds,
    pub(super) late: LateOrphans,
    pub(super) subagents: SubagentCalls,
}

/// The queued calls of one input, in arrival order, with the digest that tells their input apart.
#[derive(Debug)]
pub(super) struct PendingCalls {
    pub(super) input: InputDigest,
    pub(super) ids: VecDeque<String>,
}

impl PoolState {
    /// Takes the oldest unfinished call with exactly this input.
    pub(super) fn take_unfinished(&mut self, key: &str) -> Option<String> {
        let bucket = self.pre_tools.get(key)?;
        let position = bucket.ids.iter().position(|id| !self.ended.contains(id))?;
        self.take_at(key, position)
    }

    /// Takes the call of a request that found no unfinished call with its input.
    ///
    /// The closest unfinished call of the same tool comes first, because a hook can have changed the input. A finished
    /// call with this input only counts when no other is open. The client is asked about it like about any other, but
    /// an allow comes too late, so the hook gets a denial.
    pub(super) fn take_without_exact(
        &mut self,
        hasher: &RandomState,
        scope: &str,
        key: &str,
        input: &Value,
    ) -> Option<String> {
        let mut open = self
            .pre_tools
            .iter()
            .filter_map(|(queued_key, bucket)| {
                queued_key.strip_prefix(scope)?;
                let is_open = bucket.ids.iter().any(|id| !self.ended.contains(id));
                is_open.then_some((queued_key, &bucket.input))
            })
            .peekable();
        if open.peek().is_none() {
            return self.take_at(key, 0);
        }
        let closest = closest(hasher, input, open)?.clone();
        self.take_unfinished(&closest)
    }

    fn take_at(&mut self, key: &str, position: usize) -> Option<String> {
        let bucket = self.pre_tools.get_mut(key)?;
        let id = bucket.ids.remove(position);
        if bucket.ids.is_empty() {
            self.pre_tools.remove(key);
        }
        id
    }

    /// Retires a finished turn: its ids move to the retired map, and its unbound orphans to the late window.
    pub(super) fn retire(&mut self, calls: &[(String, String)]) {
        let mut ids: HashSet<String> = calls.iter().map(|(id, _)| id.clone()).collect();
        for (id, canonical) in calls {
            self.known_ids.remove(id);
            self.retired.insert(id, canonical);
        }
        for (key, queue) in std::mem::take(&mut self.orphans) {
            for id in queue {
                self.known_ids.remove(&id);
                self.retired.insert(&id, &id);
                self.late.push(&key, &id);
                ids.insert(id);
            }
        }
        self.aliases.retain(|raw, canonical| {
            !ids.contains(raw.as_str()) && !ids.contains(canonical.as_str())
        });
        self.ended.retain(|id| !ids.contains(id.as_str()));
        self.pre_tools.retain(|_, bucket| {
            bucket.ids.retain(|id| !ids.contains(id.as_str()));
            !bucket.ids.is_empty()
        });
    }

    /// Takes the oldest live orphan for this key, else one kept in the late window.
    pub(super) fn take_orphan(&mut self, key: &str) -> Option<String> {
        let live = self.orphans.get_mut(key).and_then(VecDeque::pop_front);
        if live.is_none() {
            return self.late.take(key);
        }
        if self.orphans.get(key).is_some_and(|queue| queue.is_empty()) {
            self.orphans.remove(key);
        }
        live
    }

    pub(super) fn insert_id(&mut self, key: String, input: InputDigest, tool_use_id: &str) -> bool {
        if self.retired.contains(tool_use_id) || !self.known_ids.insert(tool_use_id.to_owned()) {
            return false;
        }
        self.pre_tools
            .entry(key)
            .or_insert_with(|| PendingCalls {
                input,
                ids: VecDeque::new(),
            })
            .ids
            .push_back(tool_use_id.to_owned());
        true
    }
}
