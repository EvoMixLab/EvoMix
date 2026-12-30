//! One running turn: who it waits for, and how it ends.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::acp::turn::TurnEndSignal;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a turn ended, as the driver saw it.
#[derive(Clone)]
pub(crate) enum TurnEnd {
    /// Claude Code sent its end hook; `prompt_id` names the turn it belongs to.
    Signal {
        prompt_id: Option<String>,
        signal: TurnEndSignal,
    },
    /// The hook stream failed, so the session cannot be trusted any more.
    Fault(String),
    /// Claude Code ended by itself; the string says how.
    AgentEnded(String),
}

struct Slot {
    generation: u64,
    end: watch::Sender<Option<TurnEnd>>,
}

/// The turn that runs now, if any.
#[derive(Default)]
pub(crate) struct Turns {
    slot: Mutex<Option<Slot>>,
    next_generation: AtomicU64,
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
        Ok(TurnGuard {
            turns: self.clone(),
            generation,
            rx,
        })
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
    pub(crate) async fn wait(mut self) -> TurnEnd {
        loop {
            if let Some(end) = self.rx.borrow().clone() {
                return end;
            }
            if self.rx.changed().await.is_err() {
                return TurnEnd::Fault("the turn ended without a word".to_owned());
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
        }
    }
}
