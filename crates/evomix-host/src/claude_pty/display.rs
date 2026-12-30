//! Putting the `MessageDisplay` hook batches of each assistant message in order.
//!
//! Claude Code sends the text of an assistant message as batches with an index, about ten times a
//! second, and the batches can arrive out of order: a final batch may come before the one before
//! it, and two batches may swap places. The order holds every batch that arrived before the ones
//! before it, and gives out the text of each message in index order.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::Deserialize;

/// The most batches one message may hold before the order gives it out as incomplete.
pub const MAX_HELD: usize = 1024;

/// The most messages of one session that may wait for batches at the same time.
pub const MAX_MESSAGES: usize = 32;

/// The most finished messages and closed turns that are remembered to ignore their late batches.
pub const MAX_DONE: usize = 256;

/// The order is full: too many messages wait for batches. Flush it, and it takes new ones again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Full;

/// One `MessageDisplay` hook call: a piece of the text of one assistant message. Other keys of the
/// hook body, such as `cwd` and `prompt_id`, are not needed here.
#[derive(Debug, Clone, Deserialize)]
pub struct Batch {
    pub session_id: String,
    pub message_id: String,
    pub turn_id: String,
    pub index: u64,
    /// The last batch of the message, named `final` in the hook body.
    #[serde(rename = "final")]
    pub last: bool,
    pub delta: String,
}

/// What the order gives out for the adapter to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    /// The next piece of the text of a message, in order. A batch with no text gives no chunk.
    Text {
        session_id: String,
        message_id: String,
        text: String,
    },
    /// The message is complete: every batch up to its final one went out.
    Finished {
        session_id: String,
        message_id: String,
    },
    /// The message is over without its final batch: the turn ended, or the message held too many
    /// batches.
    Incomplete {
        session_id: String,
        message_id: String,
    },
}

/// Holds the batches that arrived before the ones before them, per session and message.
#[derive(Default)]
pub struct DisplayOrder {
    /// The messages that still wait for batches, by session and message, so that a flush gives
    /// them out in that order.
    messages: BTreeMap<(String, String), Message>,
    /// The messages that were finished or flushed already: a late batch of theirs is ignored.
    done: HashSet<(String, String)>,
    /// The finished messages in the order they finished, to forget the oldest past [`MAX_DONE`].
    finished_order: VecDeque<(String, String)>,
    /// The turns that showed a batch in each session since its last flush.
    seen_turns: HashMap<String, Vec<String>>,
    /// The turns that were flushed: a late batch of theirs is ignored.
    closed_turns: HashSet<(String, String)>,
    /// The closed turns in the order they closed, to forget the oldest past [`MAX_DONE`].
    closed_order: VecDeque<(String, String)>,
}

#[derive(Default)]
struct Message {
    /// The batches that wait for the ones before them, by index.
    held: BTreeMap<u64, String>,
    /// The index of the next batch to give out.
    next: u64,
    /// The index of the final batch, once it came.
    final_index: Option<u64>,
}

/// What one batch did to its message.
enum Step {
    Continue(Vec<Chunk>),
    /// The message is over, with its final batch or because it held too many.
    Done(Vec<Chunk>),
}

type Key = (String, String);

impl DisplayOrder {
    /// Takes one batch and gives out what became ready, in index order.
    ///
    /// A batch of a flushed turn, a duplicate index, or an index above the final batch is ignored.
    /// A final batch ends the message once every batch before it went out, and drops the batches
    /// above its index: they belong to no part of the message. Returns [`Full`] when a new message
    /// of that session would make more than [`MAX_MESSAGES`] wait; the refused batch is not held.
    pub fn push(&mut self, batch: Batch) -> Result<Vec<Chunk>, Full> {
        let key: Key = (batch.session_id.clone(), batch.message_id.clone());
        let turn = (batch.session_id.clone(), batch.turn_id.clone());
        if self.done.contains(&key) || self.closed_turns.contains(&turn) {
            return Ok(Vec::new());
        }
        let turns = self.seen_turns.entry(batch.session_id.clone()).or_default();
        if !turns.contains(&batch.turn_id) {
            turns.push(batch.turn_id.clone());
        }
        if !self.messages.contains_key(&key) && self.waiting_in(&batch.session_id) >= MAX_MESSAGES {
            return Err(Full);
        }
        let step = match self.messages.entry(key.clone()) {
            Entry::Occupied(mut entry) => entry.get_mut().push(&key, batch),
            Entry::Vacant(entry) => entry.insert(Message::default()).push(&key, batch),
        };
        match step {
            Step::Continue(chunks) => Ok(chunks),
            Step::Done(chunks) => {
                self.messages.remove(&key);
                self.remember_done(key);
                Ok(chunks)
            }
        }
    }

    /// The turn of `session_id` ended: gives out every batch that session still holds, in message
    /// order, each message followed by [`Chunk::Incomplete`] because its final batch never came,
    /// and refuses the batches of the turns seen since the last flush. Messages of other sessions
    /// keep waiting.
    pub fn flush(&mut self, session_id: &str) -> Vec<Chunk> {
        let keys: Vec<Key> = self
            .messages
            .keys()
            .filter(|(session, _)| session == session_id)
            .cloned()
            .collect();
        let mut chunks = Vec::new();
        for key in keys {
            if let Some(message) = self.messages.remove(&key) {
                chunks.extend(message.give_out(&key));
                self.remember_done(key);
            }
        }
        for turn_id in self.seen_turns.remove(session_id).unwrap_or_default() {
            self.remember_closed((session_id.to_owned(), turn_id));
        }
        chunks
    }

    fn remember_closed(&mut self, turn: (String, String)) {
        if self.closed_turns.insert(turn.clone()) {
            self.closed_order.push_back(turn);
        }
        while self.closed_order.len() > MAX_DONE {
            if let Some(oldest) = self.closed_order.pop_front() {
                self.closed_turns.remove(&oldest);
            }
        }
    }

    fn waiting_in(&self, session_id: &str) -> usize {
        self.messages
            .keys()
            .filter(|(session, _)| session == session_id)
            .count()
    }

    fn remember_done(&mut self, key: Key) {
        if self.done.insert(key.clone()) {
            self.finished_order.push_back(key);
        }
        while self.finished_order.len() > MAX_DONE {
            if let Some(oldest) = self.finished_order.pop_front() {
                self.done.remove(&oldest);
            }
        }
    }
}

impl Message {
    fn push(&mut self, key: &Key, batch: Batch) -> Step {
        if batch.index < self.next
            || self.held.contains_key(&batch.index)
            || self.final_index.is_some_and(|last| batch.index > last)
        {
            return Step::Continue(Vec::new());
        }
        if batch.last && self.final_index.is_none() {
            self.final_index = Some(batch.index);
            self.held.split_off(&batch.index.saturating_add(1));
        }
        self.held.insert(batch.index, batch.delta);
        if self.held.len() > MAX_HELD {
            return Step::Done(self.give_out(key));
        }
        let mut chunks = Vec::new();
        while let Some(delta) = self.held.remove(&self.next) {
            text(&mut chunks, key, delta);
            let index = self.next;
            self.next = index.saturating_add(1);
            if self.final_index == Some(index) {
                chunks.push(finished(key));
                return Step::Done(chunks);
            }
        }
        Step::Continue(chunks)
    }

    /// The message is over without its final batch: it is marked [`Chunk::Incomplete`], and the
    /// text still held past a hole is left to the transcript.
    fn give_out(&self, key: &Key) -> Vec<Chunk> {
        vec![Chunk::Incomplete {
            session_id: key.0.clone(),
            message_id: key.1.clone(),
        }]
    }
}

fn finished(key: &Key) -> Chunk {
    Chunk::Finished {
        session_id: key.0.clone(),
        message_id: key.1.clone(),
    }
}

fn text(chunks: &mut Vec<Chunk>, key: &Key, text: String) {
    if !text.is_empty() {
        chunks.push(Chunk::Text {
            session_id: key.0.clone(),
            message_id: key.1.clone(),
            text,
        });
    }
}
