//! Bounded memory of finished tool ids, so a late hook for one of them is not announced again.

use std::collections::{HashMap, VecDeque};

/// Finished calls remembered per session (about 40 turns of 100 calls); an older id may be announced again.
pub(crate) const RETIRED_IDS_CAP: usize = 4096;

#[derive(Debug)]
pub(crate) struct RetiredIds {
    capacity: usize,
    canonical_by_id: HashMap<String, String>,
    arrival: VecDeque<String>,
}

impl RetiredIds {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            canonical_by_id: HashMap::new(),
            arrival: VecDeque::new(),
        }
    }

    /// Remembers that `id` names the call `canonical`; the first mapping of an id wins.
    pub(crate) fn insert(&mut self, id: &str, canonical: &str) {
        if self.canonical_by_id.contains_key(id) {
            return;
        }
        self.canonical_by_id
            .insert(id.to_owned(), canonical.to_owned());
        self.arrival.push_back(id.to_owned());
        while self.arrival.len() > self.capacity {
            if let Some(oldest) = self.arrival.pop_front() {
                self.canonical_by_id.remove(&oldest);
            }
        }
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.canonical_by_id.contains_key(id)
    }

    pub(crate) fn canonical_of(&self, id: &str) -> Option<&str> {
        self.canonical_by_id.get(id).map(String::as_str)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.canonical_by_id.len()
    }
}

impl Default for RetiredIds {
    fn default() -> Self {
        Self::with_capacity(RETIRED_IDS_CAP)
    }
}
