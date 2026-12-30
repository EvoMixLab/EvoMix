//! One session's pairing ids: queued pre-tool ids, orphans, aliases, ended calls and retired calls.

use std::collections::{HashMap, HashSet, VecDeque};

use super::subagent_calls::SubagentCalls;
use crate::acp::late_orphans::LateOrphans;
use crate::acp::retired::RetiredIds;

/// A call whose `PreToolUse` has come and that no permission request has taken yet.
#[derive(Debug)]
pub(super) struct QueuedCall {
    id: String,
    /// Its place in the order of arrival, across all tools and inputs.
    arrival: u64,
}

#[derive(Debug, Default)]
pub(super) struct PoolState {
    pub(super) pre_tools: HashMap<String, VecDeque<QueuedCall>>,
    arrivals: u64,
    pub(super) known_ids: HashSet<String>,
    pub(super) orphans: HashMap<String, VecDeque<String>>,
    pub(super) aliases: HashMap<String, String>,
    pub(super) ended: HashSet<String>,
    pub(super) retired: RetiredIds,
    pub(super) late: LateOrphans,
    pub(super) subagents: SubagentCalls,
}

impl PoolState {
    /// Takes the oldest unfinished call with exactly this input.
    pub(super) fn take_unfinished(&mut self, key: &str) -> Option<String> {
        let queue = self.pre_tools.get(key)?;
        let position = queue
            .iter()
            .position(|call| !self.ended.contains(&call.id))?;
        self.take_at(key, position)
    }

    /// Takes the call of a request that found no unfinished call with its input.
    ///
    /// A `PreToolUse` hook of the person can change the input after ours has seen it, so the oldest unfinished call
    /// of the same tool comes next. A finished call with this input is last, and a permission for it is denied.
    pub(super) fn take_without_exact(&mut self, scope: &str, key: &str) -> Option<String> {
        let oldest = self
            .pre_tools
            .iter()
            .filter(|(queued_key, _)| queued_key.starts_with(scope))
            .filter_map(|(queued_key, queue)| {
                let mut calls = queue.iter().enumerate();
                let (position, call) = calls.find(|(_, call)| !self.ended.contains(&call.id))?;
                Some((call.arrival, position, queued_key))
            })
            .min_by_key(|(arrival, _, _)| *arrival)
            .map(|(_, position, queued_key)| (queued_key.clone(), position));
        match oldest {
            Some((queued_key, position)) => self.take_at(&queued_key, position),
            None => self.take_at(key, 0),
        }
    }

    fn take_at(&mut self, key: &str, position: usize) -> Option<String> {
        let queue = self.pre_tools.get_mut(key)?;
        let call = queue.remove(position)?;
        if queue.is_empty() {
            self.pre_tools.remove(key);
        }
        Some(call.id)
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
        self.pre_tools.retain(|_, queue| {
            queue.retain(|call| !ids.contains(call.id.as_str()));
            !queue.is_empty()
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

    pub(super) fn insert_id(&mut self, key: &str, tool_use_id: &str) -> bool {
        if self.retired.contains(tool_use_id) || !self.known_ids.insert(tool_use_id.to_owned()) {
            return false;
        }
        let call = QueuedCall {
            id: tool_use_id.to_owned(),
            arrival: self.arrivals,
        };
        self.arrivals += 1;
        self.pre_tools
            .entry(key.to_owned())
            .or_default()
            .push_back(call);
        true
    }
}
