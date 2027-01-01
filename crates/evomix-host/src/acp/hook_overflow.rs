//! Keeps hook events in arrival order while the bounded queue is full; each waiting event holds
//! its byte-budget permit, so the line needs no cap of its own.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::mpsc::{self, error::TrySendError};

use crate::acp::hook_types::HookEvent;
use crate::acp::session_entry::lock;

pub(crate) const STREAM_CLOSED: &str = "the event stream is closed";

/// An event with the byte-budget permit it holds until the stream takes it.
pub(crate) type Delivery = (HookEvent, OwnedSemaphorePermit);

/// Cheap to clone: every clone shares the same waiting line.
#[derive(Clone, Default)]
pub(crate) struct HookOverflow {
    shared: Arc<Mutex<OverflowState>>,
}

#[derive(Default)]
struct OverflowState {
    waiting: VecDeque<Delivery>,
    flusher_running: bool,
}

impl HookOverflow {
    /// Sends `event` at once when nothing is waiting; otherwise it joins the back of the line.
    pub(crate) fn deliver(
        &self,
        sender: &mpsc::Sender<Delivery>,
        event: HookEvent,
        permit: OwnedSemaphorePermit,
    ) -> Result<(), &'static str> {
        if sender.is_closed() {
            return Err(STREAM_CLOSED);
        }
        let mut state = lock(&self.shared);
        let delivery = (event, permit);
        if state.flusher_running {
            self.enqueue(&mut state, sender, delivery);
            return Ok(());
        }
        match sender.try_send(delivery) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(delivery)) => {
                self.enqueue(&mut state, sender, delivery);
                Ok(())
            }
            Err(TrySendError::Closed(_)) => Err(STREAM_CLOSED),
        }
    }

    /// Drops every event that waits, because the session has ended.
    pub(crate) fn clear(&self) {
        lock(&self.shared).waiting.clear();
    }

    fn enqueue(
        &self,
        state: &mut OverflowState,
        sender: &mpsc::Sender<Delivery>,
        delivery: Delivery,
    ) {
        state.waiting.push_back(delivery);
        if !state.flusher_running {
            state.flusher_running = true;
            tokio::spawn(run_flusher(self.shared.clone(), sender.clone()));
        }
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

fn pop(shared: &Mutex<OverflowState>) -> Option<Delivery> {
    let mut state = lock(shared);
    let delivery = state.waiting.pop_front();
    if delivery.is_none() {
        state.flusher_running = false;
    }
    delivery
}

/// Drops the waiting events because their stream has closed, which releases their budget permits.
fn abandon(shared: &Mutex<OverflowState>) {
    let mut state = lock(shared);
    state.waiting.clear();
    state.flusher_running = false;
}

/// Moves waiting events into the queue as capacity frees, holding a slot before taking each event
/// so that no newer event can overtake it. Exits once nothing waits.
async fn run_flusher(shared: Arc<Mutex<OverflowState>>, sender: mpsc::Sender<Delivery>) {
    while has_waiting(&shared) {
        let Ok(slot) = sender.reserve().await else {
            abandon(&shared);
            return;
        };
        let Some(delivery) = pop(&shared) else {
            return;
        };
        slot.send(delivery);
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::sync::Arc;

    use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

    use super::{Delivery, HookOverflow, STREAM_CLOSED};
    use crate::acp::hook_types::{HookEvent, StopHook};

    fn stop(session: &str) -> HookEvent {
        HookEvent::Stop(StopHook {
            session_id: session.to_owned(),
            ..StopHook::default()
        })
    }

    fn permit(budget: &Arc<Semaphore>) -> Result<OwnedSemaphorePermit, Box<dyn Error>> {
        Ok(Arc::clone(budget).try_acquire_many_owned(1)?)
    }

    #[tokio::test]
    async fn waiting_events_keep_their_arrival_order() -> Result<(), Box<dyn Error>> {
        let budget = Arc::new(Semaphore::new(8));
        let (sender, mut receiver) = mpsc::channel::<Delivery>(1);
        let overflow = HookOverflow::default();
        for name in ["first", "second", "third"] {
            overflow.deliver(&sender, stop(name), permit(&budget)?)?;
        }
        let mut order = Vec::new();
        for _ in 0..3 {
            let (event, _permit) = receiver.recv().await.ok_or("event")?;
            order.push(event.session_id().to_owned());
        }
        assert_eq!(order, ["first", "second", "third"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_closed_stream_refuses_every_event_and_returns_its_permit()
    -> Result<(), Box<dyn Error>> {
        let budget = Arc::new(Semaphore::new(8));
        let (sender, receiver) = mpsc::channel::<Delivery>(1);
        drop(receiver);
        let overflow = HookOverflow::default();
        assert_eq!(
            overflow.deliver(&sender, stop("late"), permit(&budget)?),
            Err(STREAM_CLOSED)
        );
        assert_eq!(budget.available_permits(), 8);
        Ok(())
    }
}
