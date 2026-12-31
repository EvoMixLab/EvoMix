//! Orphans of finished turns, kept within a byte budget so a `tool_use` that arrives late still binds to its permission's id.

use std::collections::{HashMap, VecDeque};

/// Bytes of retired orphan keys kept per session; a key holds the whole canonical tool input, so the cap counts bytes.
pub(crate) const LATE_ORPHAN_BYTE_BUDGET: usize = 1024 * 1024;

/// Bookkeeping cost of one entry on top of its key and id bytes.
const ENTRY_OVERHEAD_BYTES: usize = 64;

/// Retired orphans, bound first-in first-out per key; the oldest entries leave when the budget is full.
#[derive(Debug, Default)]
pub(crate) struct LateOrphans {
    by_key: HashMap<String, VecDeque<String>>,
    arrival: VecDeque<(String, String)>,
    bytes: usize,
}

fn entry_cost(key: &str, id: &str) -> usize {
    key.len() + id.len() + ENTRY_OVERHEAD_BYTES
}

impl LateOrphans {
    /// Keeps one retired orphan; an entry larger than the whole budget is not kept, so its late `tool_use` is announced again.
    pub(crate) fn push(&mut self, key: &str, id: &str) {
        let cost = entry_cost(key, id);
        if cost > LATE_ORPHAN_BYTE_BUDGET {
            return;
        }
        self.by_key
            .entry(key.to_owned())
            .or_default()
            .push_back(id.to_owned());
        self.arrival.push_back((key.to_owned(), id.to_owned()));
        self.bytes += cost;
        while self.bytes > LATE_ORPHAN_BYTE_BUDGET {
            let Some((old_key, old_id)) = self.arrival.pop_front() else {
                break;
            };
            self.forget(&old_key, &old_id);
            self.bytes = self.bytes.saturating_sub(entry_cost(&old_key, &old_id));
        }
    }

    /// Takes the oldest kept orphan for this key, so each late `tool_use` binds at most once.
    pub(crate) fn take(&mut self, key: &str) -> Option<String> {
        let queue = self.by_key.get_mut(key)?;
        let id = queue.pop_front()?;
        if queue.is_empty() {
            self.by_key.remove(key);
        }
        let arrived = self
            .arrival
            .iter()
            .position(|(arrived_key, arrived_id)| arrived_key == key && *arrived_id == id);
        if let Some(position) = arrived {
            self.arrival.remove(position);
        }
        self.bytes = self.bytes.saturating_sub(entry_cost(key, &id));
        Some(id)
    }

    fn forget(&mut self, key: &str, id: &str) {
        let Some(queue) = self.by_key.get_mut(key) else {
            return;
        };
        if let Some(position) = queue.iter().position(|queued| queued == id) {
            queue.remove(position);
        }
        if queue.is_empty() {
            self.by_key.remove(key);
        }
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> usize {
        self.arrival.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{LATE_ORPHAN_BYTE_BUDGET, LateOrphans};

    const KEY: &str = "Bash\u{0}{}";

    #[test]
    fn entries_bind_in_arrival_order_and_release_their_bytes() {
        let mut late = LateOrphans::default();
        late.push(KEY, "call_first");
        late.push(KEY, "call_second");
        assert_eq!(late.take(KEY), Some("call_first".to_owned()));
        assert_eq!(late.take(KEY), Some("call_second".to_owned()));
        assert_eq!(late.take(KEY), None);
        assert_eq!(late.bytes(), 0);
    }

    #[test]
    fn the_oldest_entries_leave_when_the_budget_is_full() {
        let mut late = LateOrphans::default();
        let padding = "x".repeat(4096);
        for index in 0..512 {
            late.push(&format!("{padding}{index}"), &format!("call_{index}"));
        }
        assert!(late.bytes() <= LATE_ORPHAN_BYTE_BUDGET);
        assert_eq!(late.take(&format!("{padding}0")), None);
        assert_eq!(
            late.take(&format!("{padding}511")),
            Some("call_511".to_owned())
        );
    }
}
