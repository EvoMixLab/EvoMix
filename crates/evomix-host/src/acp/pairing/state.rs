//! One session's pairing ids: queued pre-tool ids, orphans, aliases, ended calls and retired calls.

use std::collections::{HashMap, HashSet, VecDeque};

use super::subagent_calls::SubagentCalls;
use crate::acp::late_orphans::LateOrphans;
use crate::acp::retired::RetiredIds;

#[derive(Debug, Default)]
pub(super) struct PoolState {
    pub(super) pre_tools: HashMap<String, VecDeque<String>>,
    pub(super) known_ids: HashSet<String>,
    pub(super) orphans: HashMap<String, VecDeque<String>>,
    pub(super) aliases: HashMap<String, String>,
    pub(super) ended: HashSet<String>,
    pub(super) retired: RetiredIds,
    pub(super) late: LateOrphans,
    pub(super) subagents: SubagentCalls,
}

impl PoolState {
    /// Prefers an unfinished call, so a finished one answers only when nothing else is queued (and a late permission for it is denied).
    pub(super) fn take_fifo(&mut self, key: &str) -> Option<String> {
        let queue = self.pre_tools.get_mut(key)?;
        let position = queue
            .iter()
            .position(|id| !self.ended.contains(id))
            .unwrap_or(0);
        let id = queue.remove(position)?;
        if queue.is_empty() {
            self.pre_tools.remove(key);
        }
        Some(id)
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
            queue.retain(|id| !ids.contains(id.as_str()));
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
        self.pre_tools
            .entry(key.to_owned())
            .or_default()
            .push_back(tool_use_id.to_owned());
        true
    }
}
