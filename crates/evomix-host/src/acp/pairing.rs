use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::acp::token;

/// Serializes JSON with object keys sorted recursively at every depth.
pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&sorted_value(value)).unwrap_or_default()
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

fn pool_key(session_id: &str, tool_name: &str, input: &Value) -> String {
    format!("{session_id}\u{0}{}", orphan_key(tool_name, input))
}

fn orphan_key(tool_name: &str, input: &Value) -> String {
    format!("{tool_name}\u{0}{}", canonical_json(input))
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Default)]
struct PoolState {
    pre_tools: HashMap<String, VecDeque<String>>,
    known_ids: HashSet<String>,
    orphans: HashMap<String, VecDeque<String>>,
    aliases: HashMap<String, String>,
    ended: HashSet<String>,
}

impl PoolState {
    /// Prefers an unfinished call, so a finished one answers only when nothing else is queued (and a late permission for it is denied).
    fn take_fifo(&mut self, key: &str) -> Option<String> {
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

    /// Drops finished calls from the queues; their ids stay in `known_ids` so replayed hooks are still ignored.
    fn forget_ended(&mut self) {
        let ended = std::mem::take(&mut self.ended);
        self.pre_tools.retain(|_, queue| {
            queue.retain(|id| !ended.contains(id));
            !queue.is_empty()
        });
    }

    fn insert_id(&mut self, key: &str, tool_use_id: &str) -> bool {
        if !self.known_ids.insert(tool_use_id.to_owned()) {
            return false;
        }
        self.pre_tools
            .entry(key.to_owned())
            .or_default()
            .push_back(tool_use_id.to_owned());
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairMatch {
    pub tool_call_id: String,
    pub paired_pre_tool: bool,
}

/// Pairs `PermissionRequest` hooks to `PreToolUse` (or JSONL-registered) tool use ids.
///
/// Consumption is FIFO per `(session_id, tool_name, canonical tool_input)`. An unmatched request
/// waits asynchronously for at most `wait` and then gets a synthetic `call_<hex>` id.
#[derive(Clone)]
pub struct PairingPool {
    state: Arc<Mutex<PoolState>>,
    changed: watch::Sender<u64>,
}

impl PairingPool {
    pub fn new() -> Self {
        let (changed, _receiver) = watch::channel(0_u64);
        Self {
            state: Arc::new(Mutex::new(PoolState::default())),
            changed,
        }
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
        let key = pool_key(session_id, tool_name, input);
        let inserted = {
            let mut state = lock_unpoison(&self.state);
            state.insert_id(&key, tool_use_id)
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
        let key = pool_key(session_id, tool_name, input);
        let mut receiver = self.changed.subscribe();
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let change = receiver.changed();
            let paired = lock_unpoison(&self.state).take_fifo(&key);
            if let Some(id) = paired {
                return Ok(PairMatch {
                    tool_call_id: id,
                    paired_pre_tool: true,
                });
            }
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::select! {
                _ = change => continue,
                () = tokio::time::sleep_until(deadline) => break,
            }
        }
        let synthetic = self.add_synthetic(&orphan_key(tool_name, input))?;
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
        let key = orphan_key(tool_name, input);
        let mut state = lock_unpoison(&self.state);
        if let Some(existing) = state.aliases.get(real_id) {
            return Some(existing.clone());
        }
        let orphan = state.orphans.get_mut(&key)?.pop_front()?;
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

    /// Marks a finished call, so it answers a permission only when no unfinished call is queued.
    pub fn mark_ended(&self, tool_use_id: &str) {
        lock_unpoison(&self.state)
            .ended
            .insert(tool_use_id.to_owned());
    }

    /// Drops finished calls from the queues once their turn has been swept.
    pub fn forget_ended(&self) {
        lock_unpoison(&self.state).forget_ended();
    }
}

impl Default for PairingPool {
    fn default() -> Self {
        Self::new()
    }
}
