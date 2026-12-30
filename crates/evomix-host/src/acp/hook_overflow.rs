//! Keeps hook events in arrival order while the bounded event queue is full.
//!
//! Events that do not fit wait here, capped in bytes, until the consumer frees room. Only an
//! overflow past the cap, or a stream that has closed, refuses an event.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::{self, error::TrySendError};

use crate::acp::hook_types::HookEvent;
use crate::acp::session_entry::lock;

/// Hook payload bytes that may wait behind a full queue before the session is faulted.
pub(crate) const HOOK_OVERFLOW_MAX_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const STREAM_CLOSED: &str = "the event stream is closed";
pub(crate) const OVERFLOW_FULL: &str = "the waiting events exceed their byte cap";

/// Cheap to clone: every clone shares the same waiting line.
#[derive(Clone, Default)]
pub(crate) struct HookOverflow {
    shared: Arc<Mutex<OverflowState>>,
}

#[derive(Default)]
struct OverflowState {
    waiting: VecDeque<(HookEvent, usize)>,
    waiting_bytes: usize,
    flusher_running: bool,
}

impl HookOverflow {
    /// Sends `event` at once when nothing is waiting; otherwise it joins the back of the line.
    pub(crate) fn deliver(
        &self,
        sender: &mpsc::Sender<HookEvent>,
        event: HookEvent,
        bytes: usize,
    ) -> Result<(), &'static str> {
        if sender.is_closed() {
            return Err(STREAM_CLOSED);
        }
        let mut state = lock(&self.shared);
        let event = if state.flusher_running {
            event
        } else {
            match sender.try_send(event) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Full(event)) => event,
                Err(TrySendError::Closed(_)) => return Err(STREAM_CLOSED),
            }
        };
        self.enqueue(&mut state, sender, event, bytes)
    }

    fn enqueue(
        &self,
        state: &mut OverflowState,
        sender: &mpsc::Sender<HookEvent>,
        event: HookEvent,
        bytes: usize,
    ) -> Result<(), &'static str> {
        if state.waiting_bytes.saturating_add(bytes) > HOOK_OVERFLOW_MAX_BYTES {
            return Err(OVERFLOW_FULL);
        }
        state.waiting_bytes += bytes;
        state.waiting.push_back((event, bytes));
        if !state.flusher_running {
            state.flusher_running = true;
            tokio::spawn(run_flusher(self.shared.clone(), sender.clone()));
        }
        Ok(())
    }
}

/// Reports whether events wait; clears `flusher_running` in the same step when none do.
fn has_waiting(shared: &Mutex<OverflowState>) -> bool {
    let mut state = lock(shared);
    let waiting = !state.waiting.is_empty();
    if !waiting {
        state.flusher_running = false;
    }
    waiting
}

fn pop(shared: &Mutex<OverflowState>) -> Option<HookEvent> {
    let mut state = lock(shared);
    match state.waiting.pop_front() {
        Some((event, bytes)) => {
            state.waiting_bytes = state.waiting_bytes.saturating_sub(bytes);
            Some(event)
        }
        None => {
            state.flusher_running = false;
            None
        }
    }
}

/// Drops the waiting events because their stream has closed; later deliveries are refused.
fn abandon(shared: &Mutex<OverflowState>) {
    let mut state = lock(shared);
    state.waiting.clear();
    state.waiting_bytes = 0;
    state.flusher_running = false;
}

/// Moves waiting events into the queue as capacity frees, holding a slot before taking each event
/// so that no newer event can overtake it. Exits once nothing waits.
async fn run_flusher(shared: Arc<Mutex<OverflowState>>, sender: mpsc::Sender<HookEvent>) {
    while has_waiting(&shared) {
        let Ok(permit) = sender.reserve().await else {
            abandon(&shared);
            return;
        };
        let Some(event) = pop(&shared) else {
            return;
        };
        permit.send(event);
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::{HOOK_OVERFLOW_MAX_BYTES, HookOverflow, OVERFLOW_FULL, STREAM_CLOSED};
    use crate::acp::hook_types::{HookEvent, StopHook};

    fn stop(session: &str) -> HookEvent {
        HookEvent::Stop(StopHook {
            session_id: session.to_owned(),
            ..StopHook::default()
        })
    }

    #[tokio::test]
    async fn waiting_events_keep_their_arrival_order() -> Result<(), Box<dyn std::error::Error>> {
        let (sender, mut receiver) = mpsc::channel(1);
        let overflow = HookOverflow::default();
        for name in ["first", "second", "third"] {
            overflow.deliver(&sender, stop(name), 1)?;
        }
        let mut order = Vec::new();
        for _ in 0..3 {
            let event = receiver.recv().await.ok_or("event")?;
            order.push(event.session_id().to_owned());
        }
        assert_eq!(order, ["first", "second", "third"]);
        Ok(())
    }

    #[tokio::test]
    async fn an_overflow_past_its_byte_cap_is_refused() {
        let (sender, _receiver) = mpsc::channel(1);
        let overflow = HookOverflow::default();
        assert!(overflow.deliver(&sender, stop("fills-queue"), 0).is_ok());
        assert_eq!(
            overflow.deliver(&sender, stop("too-big"), HOOK_OVERFLOW_MAX_BYTES + 1),
            Err(OVERFLOW_FULL)
        );
    }

    #[tokio::test]
    async fn a_closed_stream_refuses_every_event() {
        let (sender, receiver) = mpsc::channel(1);
        drop(receiver);
        let overflow = HookOverflow::default();
        assert_eq!(
            overflow.deliver(&sender, stop("late"), 1),
            Err(STREAM_CLOSED)
        );
    }
}
