use std::collections::hash_map::RandomState;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::acp::token;

mod changed_input;
mod digest;
mod state;
mod subagent_calls;

use digest::InputDigest;
use state::PoolState;

/// Serializes JSON with object keys sorted recursively at every depth.
pub fn canonical_json(value: &Value) -> String {
    sorted_value(value).to_string()
}

fn sorted_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let mut sorted = Map::new();
            for (key, child) in entries {
                sorted.insert(key.clone(), sorted_value(child));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_value).collect()),
        other => other.clone(),
    }
}

/// What the keys of all calls of one tool in one session begin with.
fn tool_scope(session_id: &str, tool_name: &str) -> String {
    format!("{session_id}\u{0}{tool_name}\u{0}")
}

/// The key of an input's queued calls; the digest keeps the input text out of the map.
fn pool_key(session_id: &str, tool_name: &str, input: &InputDigest) -> String {
    format!(
        "{}{:016x}",
        tool_scope(session_id, tool_name),
        input.whole()
    )
}

fn orphan_key(tool_name: &str, input: &InputDigest) -> String {
    format!("{tool_name}\u{0}{:016x}", input.whole())
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairMatch {
    pub tool_call_id: String,
    pub paired_pre_tool: bool,
}

/// Pairs `PermissionRequest` hooks to `PreToolUse` (or JSONL-registered) tool use ids.
///
/// Consumption is FIFO per `(session_id, tool_name, canonical tool_input)`, unfinished calls first. An unmatched
/// request waits asynchronously for at most `wait`. Then it gets the unfinished call of its tool with the closest
/// input, or else a synthetic `call_<hex>` id.
#[derive(Clone)]
pub struct PairingPool {
    state: Arc<Mutex<PoolState>>,
    changed: watch::Sender<u64>,
    /// The keyed hash that turns inputs into digests, so no input text stays in memory.
    hasher: RandomState,
}

#[cfg(test)]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PoolCounts {
    pub(crate) known: usize,
    pub(crate) queued: usize,
    pub(crate) orphans: usize,
    pub(crate) aliases: usize,
    pub(crate) retired: usize,
    pub(crate) late: usize,
    pub(crate) late_bytes: usize,
}

impl PairingPool {
    #[cfg(test)]
    pub(crate) fn counts(&self) -> PoolCounts {
        let state = lock_unpoison(&self.state);
        PoolCounts {
            known: state.known_ids.len(),
            queued: state
                .pre_tools
                .values()
                .map(|bucket| bucket.ids.len())
                .sum(),
            orphans: state.orphans.values().map(|queue| queue.len()).sum(),
            aliases: state.aliases.len(),
            retired: state.retired.len(),
            late: state.late.entries(),
            late_bytes: state.late.bytes(),
        }
    }

    pub fn new() -> Self {
        let (changed, _receiver) = watch::channel(0_u64);
        Self {
            state: Arc::new(Mutex::new(PoolState::default())),
            changed,
            hasher: RandomState::new(),
        }
    }

    /// Drops every id of this session, which has ended, so its memory is released with its calls.
    pub(crate) fn clear(&self) {
        let released = std::mem::take(&mut *lock_unpoison(&self.state));
        drop(released);
    }

    pub fn record_pre_tool(
        &self,
        session_id: &str,
        tool_name: &str,
        input: &Value,
        tool_use_id: &str,
    ) -> bool {
        self.push_pairable(session_id, tool_name, input, tool_use_id)
    }

    /// Registers a tool id from transcript JSONL so permission pairing can consume it.
    pub fn bind_known_tool(
        &self,
        session_id: &str,
        tool_name: &str,
        input: &Value,
        tool_use_id: &str,
    ) -> bool {
        self.push_pairable(session_id, tool_name, input, tool_use_id)
    }

    fn push_pairable(
        &self,
        session_id: &str,
        tool_name: &str,
        input: &Value,
        tool_use_id: &str,
    ) -> bool {
        if tool_use_id.is_empty() {
            return false;
        }
        let digest = InputDigest::of(&self.hasher, input);
        let key = pool_key(session_id, tool_name, &digest);
        let inserted = {
            let mut state = lock_unpoison(&self.state);
            state.insert_id(key, digest, tool_use_id)
        };
        if inserted {
            self.changed
                .send_modify(|generation| *generation = generation.wrapping_add(1));
        }
        inserted
    }

    pub async fn pair_or_fallback(
        &self,
        session_id: &str,
        tool_name: &str,
        input: &Value,
        wait: Duration,
    ) -> io::Result<PairMatch> {
        let digest = InputDigest::of(&self.hasher, input);
        let key = pool_key(session_id, tool_name, &digest);
        let scope = tool_scope(session_id, tool_name);
        let mut receiver = self.changed.subscribe();
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let change = receiver.changed();
            let waited = tokio::time::Instant::now() >= deadline;
            let paired = {
                let mut state = lock_unpoison(&self.state);
                match state.take_unfinished(&key) {
                    None if waited => state.take_without_exact(&self.hasher, &scope, &key, input),
                    exact => exact,
                }
            };
            if let Some(id) = paired {
                return Ok(PairMatch {
                    tool_call_id: id,
                    paired_pre_tool: true,
                });
            }
            if waited {
                break;
            }
            tokio::select! {
                _ = change => {}
                () = tokio::time::sleep_until(deadline) => {}
            }
        }
        let synthetic = self.add_synthetic(&orphan_key(tool_name, &digest))?;
        Ok(PairMatch {
            tool_call_id: synthetic,
            paired_pre_tool: false,
        })
    }

    fn add_synthetic(&self, key: &str) -> io::Result<String> {
        let id = token::random_call_id()?;
        let mut state = lock_unpoison(&self.state);
        state.known_ids.insert(id.clone());
        state
            .orphans
            .entry(key.to_owned())
            .or_default()
            .push_back(id.clone());
        Ok(id)
    }

    /// Binds a real `tool_use_id` to an unbound synthetic `call_...` id with the same tool+input key.
    pub fn bind_orphan(&self, tool_name: &str, input: &Value, real_id: &str) -> Option<String> {
        if real_id.is_empty() {
            return None;
        }
        let digest = InputDigest::of(&self.hasher, input);
        let key = orphan_key(tool_name, &digest);
        let mut state = lock_unpoison(&self.state);
        if let Some(existing) = state.aliases.get(real_id) {
            return Some(existing.clone());
        }
        let orphan = state.take_orphan(&key)?;
        state.aliases.insert(real_id.to_owned(), orphan.clone());
        Some(orphan)
    }

    /// Maps a raw id (including a real `tool_use_id` bound to a synthetic id) to its ACP `toolCallId`.
    pub fn canonical_id(&self, raw_id: &str) -> String {
        lock_unpoison(&self.state)
            .aliases
            .get(raw_id)
            .cloned()
            .unwrap_or_else(|| raw_id.to_owned())
    }

    /// Whether a call has ended, as far as its end has been recorded.
    pub(crate) fn is_ended(&self, tool_use_id: &str) -> bool {
        lock_unpoison(&self.state).ended.contains(tool_use_id)
    }

    #[cfg(test)]
    pub(crate) fn ended_count(&self) -> usize {
        lock_unpoison(&self.state).ended.len()
    }

    /// Marks a finished call, so it answers a permission only when no unfinished call is queued.
    pub fn mark_ended(&self, tool_use_id: &str) {
        lock_unpoison(&self.state)
            .ended
            .insert(tool_use_id.to_owned());
    }

    /// Retires the calls of a finished turn as `(id, canonical id)` pairs; see `PoolState::retire`.
    pub(crate) fn retire(&self, calls: &[(String, String)]) {
        lock_unpoison(&self.state).retire(calls);
    }

    pub(crate) fn is_retired(&self, tool_use_id: &str) -> bool {
        lock_unpoison(&self.state).retired.contains(tool_use_id)
    }

    /// The ACP `toolCallId` of a retired raw id, so a late JSONL event still names the same call.
    pub(crate) fn retired_canonical(&self, raw_id: &str) -> Option<String> {
        lock_unpoison(&self.state)
            .retired
            .canonical_of(raw_id)
            .map(str::to_owned)
    }
}

impl Default for PairingPool {
    fn default() -> Self {
        Self::new()
    }
}
