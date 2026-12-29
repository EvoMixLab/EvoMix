use std::collections::{HashMap, HashSet, VecDeque};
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
}

impl PoolState {
    fn take_fifo(&mut self, key: &str) -> Option<String> {
        let queue = self.pre_tools.get_mut(key)?;
        let id = queue.pop_front()?;
        if queue.is_empty() {
            self.pre_tools.remove(key);
        }
        Some(id)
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
    ) -> PairMatch {
        let key = pool_key(session_id, tool_name, input);
        let mut receiver = self.changed.subscribe();
        if wait > Duration::ZERO {
            let deadline = tokio::time::Instant::now() + wait;
            loop {
                let change = receiver.changed();
                {
                    let mut state = lock_unpoison(&self.state);
                    if let Some(id) = state.take_fifo(&key) {
                        return PairMatch {
                            tool_call_id: id,
                            paired_pre_tool: true,
                        };
                    }
                }
                tokio::select! {
                    _ = change => continue,
                    () = tokio::time::sleep_until(deadline) => break,
                }
            }
        }
        let synthetic = self.add_synthetic(&orphan_key(tool_name, input));
        PairMatch {
            tool_call_id: synthetic,
            paired_pre_tool: false,
        }
    }

    fn add_synthetic(&self, key: &str) -> String {
        let id = token::random_call_id();
        let mut state = lock_unpoison(&self.state);
        state.known_ids.insert(id.clone());
        state
            .orphans
            .entry(key.to_owned())
            .or_default()
            .push_back(id.clone());
        id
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
}

impl Default for PairingPool {
    fn default() -> Self {
        Self::new()
    }
}
