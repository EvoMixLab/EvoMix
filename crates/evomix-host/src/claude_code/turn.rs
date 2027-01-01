//! One running turn: who it waits for, and how it ends.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::acp::turn::TurnEndSignal;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a turn ended, as the driver saw it.
#[derive(Clone, Debug)]
pub(crate) enum TurnEnd {
    /// Claude Code sent its end hook and the transcript's last row of the turn was read;
    /// `prompt_id` names the turn the hook belongs to.
    Signal {
        prompt_id: Option<String>,
        signal: TurnEndSignal,
    },
    /// Claude Code finished but the transcript's last row did not come, so the turn is not saved.
    NotSaved { prompt_id: Option<String> },
    /// The hook stream or the transcript failed, so the session cannot be trusted any more.
    Fault(Fault),
    /// Claude Code ended by itself; the string says how.
    AgentEnded(String),
}

impl TurnEnd {
    /// Whether this end, which came while a message was still being sent, is the end of work
    /// Claude Code started itself and so does not end the prompt; `Some(normal)` for its normal end.
    pub(crate) fn other_work(&self) -> Option<bool> {
        match self {
            Self::Signal { signal, .. } => Some(matches!(signal, TurnEndSignal::Stop { .. })),
            Self::NotSaved { .. } => Some(false),
            Self::Fault(_) | Self::AgentEnded(_) => None,
        }
    }

    /// The turn that ended, as its end hook named it.
    pub(crate) fn prompt_id(&self) -> Option<&str> {
        match self {
            Self::Signal { prompt_id, .. } | Self::NotSaved { prompt_id } => prompt_id.as_deref(),
            Self::Fault(_) | Self::AgentEnded(_) => None,
        }
    }
}

/// A failure that stays for the life of the session, with the kind its ACP error carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    pub(crate) kind: String,
    /// What was wrong, for `error.data.detail`.
    pub(crate) detail: String,
    pub(crate) message: String,
}

struct Slot {
    generation: u64,
    end: watch::Sender<Option<TurnEnd>>,
}

/// The turn that runs now, if any.
pub(crate) struct Turns {
    slot: Mutex<Option<Slot>>,
    next_generation: AtomicU64,
    /// A prompt holds the slot, but its first poll has not begun the turn yet.
    starting: AtomicBool,
    /// Counts the turns that have given the slot up, to wake whoever waits for that.
    freed: watch::Sender<u64>,
}

impl Default for Turns {
    fn default() -> Self {
        Self {
            slot: Mutex::new(None),
            next_generation: AtomicU64::new(0),
            starting: AtomicBool::new(false),
            freed: watch::channel(0).0,
        }
    }
}

/// A running turn that the prompt holds; dropping it gives the slot up without an outcome.
pub(crate) struct TurnGuard {
    turns: Arc<Turns>,
    generation: u64,
    rx: watch::Receiver<Option<TurnEnd>>,
}

impl Turns {
    /// Starts a turn, unless one already runs.
    pub(crate) fn begin(self: &Arc<Self>) -> Result<TurnGuard, DriverError> {
        let mut slot = lock(&self.slot);
        if slot.is_some() {
            return Err(DriverError::general("A turn is already running"));
        }
        let generation = self.next_generation.fetch_add(1, Ordering::SeqCst);
        let (end, rx) = watch::channel(None);
        *slot = Some(Slot { generation, end });
        self.starting.store(true, Ordering::SeqCst);
        Ok(TurnGuard {
            turns: self.clone(),
            generation,
            rx,
        })
    }

    /// Whether a prompt holds the slot but its turn has not begun yet: a cancel that comes
    /// before the first poll must still find the turn.
    pub(crate) fn is_starting(&self) -> bool {
        self.starting.load(Ordering::SeqCst)
    }

    /// Whether a prompt holds the slot, begun or on its way.
    pub(crate) fn holds_slot(&self) -> bool {
        lock(&self.slot).is_some()
    }

    /// Waits until no prompt holds the slot any more, so its turn has settled.
    pub(crate) async fn wait_free(&self) {
        let mut freed = self.freed.subscribe();
        while self.holds_slot() {
            if freed.changed().await.is_err() {
                return;
            }
        }
    }

    /// The turn began, so the turn state speaks for it from now on.
    pub(crate) fn mark_begun(&self) {
        self.starting.store(false, Ordering::SeqCst);
    }

    /// Forgets the end the running turn was given, so [`TurnGuard::wait`] waits for the next one:
    /// the end of work Claude Code started itself does not end the prompt that waits for its message.
    pub(crate) fn clear_end(&self) {
        if let Some(slot) = lock(&self.slot).as_ref() {
            slot.end.send_modify(|end| *end = None);
        }
    }

    /// Ends the running turn with `end`; a turn that already ended stays as it ended.
    pub(crate) fn end(&self, end: TurnEnd) {
        if let Some(slot) = lock(&self.slot).as_ref() {
            slot.end.send_if_modified(|current| {
                if current.is_none() {
                    *current = Some(end.clone());
                    true
                } else {
                    false
                }
            });
        }
    }
}

impl TurnGuard {
    /// Waits until the turn ends.
    pub(crate) async fn wait(&mut self) -> TurnEnd {
        loop {
            if let Some(end) = self.rx.borrow().clone() {
                return end;
            }
            if self.rx.changed().await.is_err() {
                return TurnEnd::Fault(Fault {
                    kind: "session_fault".to_owned(),
                    detail: "the turn ended without a word".to_owned(),
                    message: "the turn ended without a word".to_owned(),
                });
            }
        }
    }
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        let mut slot = lock(&self.turns.slot);
        if slot
            .as_ref()
            .is_some_and(|current| current.generation == self.generation)
        {
            *slot = None;
            self.turns.starting.store(false, Ordering::SeqCst);
            self.turns.freed.send_modify(|count| *count += 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_second_turn_while_one_runs_is_refused() {
        let turns = Arc::new(Turns::default());
        let guard = match turns.begin() {
            Ok(guard) => guard,
            Err(_) => panic!("the first turn must start"),
        };
        assert!(turns.begin().is_err(), "only one turn runs at a time");
        drop(guard);
        assert!(
            turns.begin().is_ok(),
            "the slot is free after the turn is given up"
        );
    }

    #[tokio::test]
    async fn a_turn_keeps_the_first_end_it_was_given() {
        let turns = Arc::new(Turns::default());
        let mut guard = match turns.begin() {
            Ok(guard) => guard,
            Err(_) => panic!("the turn must start"),
        };
        turns.end(TurnEnd::NotSaved { prompt_id: None });
        turns.end(TurnEnd::AgentEnded("later".to_owned()));
        let end = guard.wait().await;
        assert!(
            matches!(end, TurnEnd::NotSaved { .. }),
            "the first end stands"
        );
    }
}
