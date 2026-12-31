//! Putting the `MessageDisplay` hook batches of each assistant message in order.
//!
//! The batches can arrive out of order: a final batch may come before the one before it, and two
//! batches may swap places. The order holds each batch until the ones before it arrived.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet, VecDeque};

use serde::Deserialize;

/// The most batches one message may hold before the order gives it out as incomplete.
pub const MAX_HELD: usize = 1024;

/// The most messages that may wait for batches at the same time.
pub const MAX_MESSAGES: usize = 32;

/// The most finished messages, and the most closed prompts, that are remembered to ignore their
/// late batches.
pub const MAX_DONE: usize = 256;

/// One `MessageDisplay` hook call: a piece of the text of one assistant message. Other keys of the
/// hook body, such as `cwd` and `session_id`, are not needed here.
#[derive(Debug, Clone, Deserialize)]
pub struct Batch {
    pub message_id: String,
    pub prompt_id: String,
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
    Text { message_id: String, text: String },
    /// The message is complete: every batch up to its final one went out.
    Finished { message_id: String },
    /// The message is over without its final batch: its prompt ended, it held too many batches, or
    /// too many messages waited. The text it still held past a hole is left to the transcript.
    Incomplete { message_id: String },
}

/// Holds the batches that arrived before the ones before them, for one session.
#[derive(Default)]
pub struct DisplayOrder {
    /// The messages that still wait for batches, by message id.
    messages: BTreeMap<String, Message>,
    /// The ids of the waiting messages, longest-waiting first.
    waiting: VecDeque<String>,
    /// The messages that were finished or given out already: a late batch of theirs is ignored.
    done: HashSet<String>,
    /// The finished messages in the order they finished, to forget the oldest past [`MAX_DONE`].
    finished_order: VecDeque<String>,
    /// The prompts that showed a batch since the last flush.
    seen_prompts: Vec<String>,
    /// The prompts that were flushed: a late batch of theirs is ignored.
    closed_prompts: HashSet<String>,
    /// The closed prompts in the order they closed, to forget the oldest past [`MAX_DONE`].
    closed_order: VecDeque<String>,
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

impl DisplayOrder {
    /// Takes one batch and gives out what became ready, in index order.
    ///
    /// A batch of a finished message or a flushed prompt, a duplicate index, or an index above the
    /// final batch is ignored. A final batch ends the message once every batch before it went out
    /// and drops the batches above its index. When [`MAX_MESSAGES`] messages already wait, the
    /// longest-waiting one is given out as [`Chunk::Incomplete`] before the new one is taken.
    pub fn push(&mut self, batch: Batch) -> Vec<Chunk> {
        if self.done.contains(&batch.message_id) || self.closed_prompts.contains(&batch.prompt_id) {
            return Vec::new();
        }
        if !self.seen_prompts.contains(&batch.prompt_id) {
            self.seen_prompts.push(batch.prompt_id.clone());
        }
        let mut chunks = Vec::new();
        if !self.messages.contains_key(&batch.message_id) {
            if self.messages.len() >= MAX_MESSAGES {
                self.give_out_oldest(&mut chunks);
            }
            self.waiting.push_back(batch.message_id.clone());
        }
        let id = batch.message_id.clone();
        let step = match self.messages.entry(id.clone()) {
            Entry::Occupied(mut entry) => entry.get_mut().push(&id, batch),
            Entry::Vacant(entry) => entry.insert(Message::default()).push(&id, batch),
        };
        match step {
            Step::Continue(more) => chunks.extend(more),
            Step::Done(more) => {
                chunks.extend(more);
                self.messages.remove(&id);
                self.waiting.retain(|waiting| waiting != &id);
                self.remember_done(id);
            }
        }
        chunks
    }

    /// The prompt ended: gives out every waiting message as [`Chunk::Incomplete`] and ignores
    /// later batches of the prompts seen since the last flush and of `prompt_id`.
    pub fn flush(&mut self, prompt_id: &str) -> Vec<Chunk> {
        let chunks = self.give_out_all();
        for seen in std::mem::take(&mut self.seen_prompts) {
            self.remember_closed(seen);
        }
        self.remember_closed(prompt_id.to_owned());
        chunks
    }

    /// The session ended: gives out every waiting message as [`Chunk::Incomplete`] and ignores
    /// later batches of the prompts that showed a batch.
    pub fn flush_all(&mut self) -> Vec<Chunk> {
        let chunks = self.give_out_all();
        for seen in std::mem::take(&mut self.seen_prompts) {
            self.remember_closed(seen);
        }
        chunks
    }

    fn give_out_all(&mut self) -> Vec<Chunk> {
        let mut chunks = Vec::new();
        while let Some(id) = self.waiting.pop_front() {
            if self.messages.remove(&id).is_some() {
                chunks.push(incomplete(&id));
                self.remember_done(id);
            }
        }
        chunks
    }

    /// Gives out the message that has waited longest as incomplete, so that a new one fits.
    fn give_out_oldest(&mut self, chunks: &mut Vec<Chunk>) {
        let Some(oldest) = self.waiting.pop_front() else {
            return;
        };
        if self.messages.remove(&oldest).is_some() {
            chunks.push(incomplete(&oldest));
            self.remember_done(oldest);
        }
    }

    fn remember_closed(&mut self, prompt: String) {
        if self.closed_prompts.insert(prompt.clone()) {
            self.closed_order.push_back(prompt);
        }
        while self.closed_order.len() > MAX_DONE {
            if let Some(oldest) = self.closed_order.pop_front() {
                self.closed_prompts.remove(&oldest);
            }
        }
    }

    fn remember_done(&mut self, id: String) {
        if self.done.insert(id.clone()) {
            self.finished_order.push_back(id);
        }
        while self.finished_order.len() > MAX_DONE {
            if let Some(oldest) = self.finished_order.pop_front() {
                self.done.remove(&oldest);
            }
        }
    }
}

impl Message {
    fn push(&mut self, message_id: &str, batch: Batch) -> Step {
        if batch.index < self.next
            || self.held.contains_key(&batch.index)
            || self.final_index.is_some_and(|last| batch.index > last)
        {
            return Step::Continue(Vec::new());
        }
        // A final batch below the end seen before lowers it and drops what is above it.
        if batch.last && self.final_index.is_none_or(|last| batch.index < last) {
            self.final_index = Some(batch.index);
            self.held.split_off(&batch.index.saturating_add(1));
        }
        self.held.insert(batch.index, batch.delta);
        let mut chunks = Vec::new();
        while let Some(delta) = self.held.remove(&self.next) {
            text(&mut chunks, message_id, delta);
            let index = self.next;
            self.next = index.saturating_add(1);
            if self.final_index == Some(index) {
                chunks.push(finished(message_id));
                return Step::Done(chunks);
            }
        }
        // Checked after the drain, so a batch that fills a hole does not end the message.
        if self.held.len() > MAX_HELD {
            chunks.push(incomplete(message_id));
            return Step::Done(chunks);
        }
        Step::Continue(chunks)
    }
}

fn finished(message_id: &str) -> Chunk {
    Chunk::Finished {
        message_id: message_id.to_owned(),
    }
}

fn incomplete(message_id: &str) -> Chunk {
    Chunk::Incomplete {
        message_id: message_id.to_owned(),
    }
}

fn text(chunks: &mut Vec<Chunk>, message_id: &str, text: String) {
    if !text.is_empty() {
        chunks.push(Chunk::Text {
            message_id: message_id.to_owned(),
            text,
        });
    }
}
