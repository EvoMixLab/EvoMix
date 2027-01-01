use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};

use crate::acp::hook_overflow::{Delivery, HookOverflow};
use crate::acp::hook_types::{
    InterruptHook, MessageDisplayHook, PermissionDeniedHook, PostToolUseFailureHook,
    PostToolUseHook, PreToolUseHook, SessionStartHook, StopFailureHook, StopHook,
    SubagentStartHook, SubagentStopHook, UserPromptSubmitHook,
};

/// Payload bytes of hook events and tool actions in flight; the parsed form can take more memory
/// than its payload.
pub(crate) const HOOK_BYTE_BUDGET: usize = 64 * 1024 * 1024;
/// Bytes charged for each event on top of its payload, so many small events are bounded as well.
pub(crate) const EVENT_OVERHEAD_BYTES: usize = 1024;
pub(crate) const BUDGET_FULL: &str = "the in-flight hook events exceed their byte budget";

/// Non-blocking sender for non-permission hook events; a refused event (budget full or stream
/// closed) answers HTTP 503.
#[derive(Clone)]
pub struct HookEventSender {
    pub(crate) sender: mpsc::Sender<Delivery>,
    pub(crate) fault_tx: watch::Sender<Option<String>>,
    pub(crate) overflow: HookOverflow,
    pub(crate) budget: Arc<Semaphore>,
    /// Turns to `true` when the session ends, so its stream gives no more events to the driver.
    pub(crate) closed: watch::Sender<bool>,
}

impl HookEventSender {
    /// `bytes` is the event's payload size; it stays charged against the byte budget until the stream takes the event.
    pub fn try_send(&self, event: HookEvent, bytes: usize) -> Result<(), &'static str> {
        let permit = self.charge(bytes)?;
        self.overflow.deliver(&self.sender, event, permit)
    }

    /// Takes `bytes` plus the per-event overhead from the budget; dropping the permit gives them back.
    pub(crate) fn charge(&self, bytes: usize) -> Result<OwnedSemaphorePermit, &'static str> {
        let cost =
            u32::try_from(bytes.saturating_add(EVENT_OVERHEAD_BYTES)).map_err(|_| BUDGET_FULL)?;
        Arc::clone(&self.budget)
            .try_acquire_many_owned(cost)
            .map_err(|_| BUDGET_FULL)
    }

    /// Ends the stream of this session: events that waited are dropped, and the driver gets no more of them.
    pub(crate) fn end_stream(&self) {
        self.closed.send_replace(true);
        self.overflow.clear();
    }

    /// Records an ingress fault once so the owning driver can abort the affected session.
    pub fn report_fault(&self, reason: String) {
        let _ = self.fault_tx.send_if_modified(|slot| {
            if slot.is_none() {
                tracing::warn!(%reason, "session hook fault recorded");
                *slot = Some(reason);
                true
            } else {
                false
            }
        });
    }
}

/// Non-permission hook events delivered to the session runtime.
///
/// `PermissionRequest` is not here because it is answered by the permission state machine.
#[derive(Debug, Clone, PartialEq)]
pub enum HookEvent {
    PreToolUse(PreToolUseHook),
    PostToolUse(PostToolUseHook),
    PostToolUseFailure(PostToolUseFailureHook),
    PermissionDenied(PermissionDeniedHook),
    MessageDisplay(MessageDisplayHook),
    Stop(StopHook),
    StopFailure(StopFailureHook),
    Interrupt(InterruptHook),
    SubagentStart(SubagentStartHook),
    SubagentStop(SubagentStopHook),
    SessionStart(SessionStartHook),
    UserPromptSubmit(UserPromptSubmitHook),
}

impl HookEvent {
    pub fn session_id(&self) -> &str {
        match self {
            Self::PreToolUse(event) => &event.session_id,
            Self::PostToolUse(event) => &event.session_id,
            Self::PostToolUseFailure(event) => &event.session_id,
            Self::PermissionDenied(event) => &event.session_id,
            Self::MessageDisplay(event) => &event.session_id,
            Self::Stop(event) => &event.session_id,
            Self::StopFailure(event) => &event.session_id,
            Self::Interrupt(event) => &event.session_id,
            Self::SubagentStart(event) => &event.session_id,
            Self::SubagentStop(event) => &event.session_id,
            Self::SessionStart(event) => &event.session_id,
            Self::UserPromptSubmit(event) => &event.session_id,
        }
    }

    /// Per user submission id when the hook carries one (used by PTY turn attribution).
    pub fn prompt_id(&self) -> Option<&str> {
        match self {
            Self::PreToolUse(event) => event.prompt_id.as_deref(),
            Self::PostToolUse(event) => event.prompt_id.as_deref(),
            Self::PostToolUseFailure(event) => event.prompt_id.as_deref(),
            Self::PermissionDenied(event) => event.prompt_id.as_deref(),
            Self::MessageDisplay(event) => event.prompt_id.as_deref(),
            Self::Stop(event) => event.prompt_id.as_deref(),
            Self::StopFailure(event) => event.prompt_id.as_deref(),
            Self::Interrupt(event) => event.prompt_id.as_deref(),
            Self::SubagentStart(event) => event.prompt_id.as_deref(),
            Self::SubagentStop(event) => event.prompt_id.as_deref(),
            Self::SessionStart(event) => event.prompt_id.as_deref(),
            Self::UserPromptSubmit(event) => event.prompt_id.as_deref(),
        }
    }

    pub fn hook_name(&self) -> &'static str {
        match self {
            Self::PreToolUse(_) => "PreToolUse",
            Self::PostToolUse(_) => "PostToolUse",
            Self::PostToolUseFailure(_) => "PostToolUseFailure",
            Self::PermissionDenied(_) => "PermissionDenied",
            Self::MessageDisplay(_) => "MessageDisplay",
            Self::Stop(_) => "Stop",
            Self::StopFailure(_) => "StopFailure",
            Self::Interrupt(_) => "Interrupt",
            Self::SubagentStart(_) => "SubagentStart",
            Self::SubagentStop(_) => "SubagentStop",
            Self::SessionStart(_) => "SessionStart",
            Self::UserPromptSubmit(_) => "UserPromptSubmit",
        }
    }
}

/// Receiving end of [`HookEvent`] delivered for one session, with its ingress fault watch.
#[derive(Debug)]
pub struct HookEventStream {
    pub(crate) receiver: mpsc::Receiver<Delivery>,
    pub(crate) fault_rx: watch::Receiver<Option<String>>,
    pub(crate) closed: watch::Receiver<bool>,
}

impl HookEventStream {
    /// `None` once the session has ended, even when events still wait in the queue.
    pub async fn recv(&mut self) -> Option<HookEvent> {
        if *self.closed.borrow() {
            return None;
        }
        let mut closed = self.closed.clone();
        tokio::select! {
            biased;
            _ = closed.wait_for(|ended| *ended) => None,
            // The budget permit is released as the event leaves the stream.
            delivery = self.receiver.recv() => delivery.map(|(event, _budget)| event),
        }
    }

    pub fn try_recv(&mut self) -> Result<HookEvent, mpsc::error::TryRecvError> {
        if *self.closed.borrow() {
            return Err(mpsc::error::TryRecvError::Disconnected);
        }
        self.receiver.try_recv().map(|(event, _budget)| event)
    }

    /// Non-None once a non-droppable hook event could not be delivered to this stream.
    pub fn fault_reason(&self) -> Option<String> {
        self.fault_rx.borrow().clone()
    }

    pub fn fault_watch(&self) -> watch::Receiver<Option<String>> {
        self.fault_rx.clone()
    }
}

/// Creates a bounded hook event stream pair with room for `capacity` pending events.
pub fn hook_event_channel(capacity: usize) -> (HookEventSender, HookEventStream) {
    hook_event_channel_with_budget(capacity, HOOK_BYTE_BUDGET)
}

/// [`hook_event_channel`] with an explicit in-flight byte budget.
pub(crate) fn hook_event_channel_with_budget(
    capacity: usize,
    budget_bytes: usize,
) -> (HookEventSender, HookEventStream) {
    let (sender, receiver) = mpsc::channel(capacity.max(1));
    let (fault_tx, fault_rx) = watch::channel(None);
    let (closed_tx, closed_rx) = watch::channel(false);
    (
        HookEventSender {
            sender,
            fault_tx,
            overflow: HookOverflow::default(),
            budget: Arc::new(Semaphore::new(budget_bytes)),
            closed: closed_tx,
        },
        HookEventStream {
            receiver,
            fault_rx,
            closed: closed_rx,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{BUDGET_FULL, HookEvent, hook_event_channel_with_budget};
    use crate::acp::hook_types::StopHook;

    fn stop(session: &str) -> HookEvent {
        HookEvent::Stop(StopHook {
            session_id: session.to_owned(),
            ..StopHook::default()
        })
    }

    #[tokio::test]
    async fn an_ended_stream_gives_no_event_that_waited() -> Result<(), Box<dyn std::error::Error>>
    {
        let (sender, mut stream) = hook_event_channel_with_budget(8, 4096);
        sender.try_send(stop("first"), 1000)?;
        sender.try_send(stop("second"), 1000)?;
        sender.end_stream();
        assert!(
            stream.recv().await.is_none(),
            "the driver gets no waiting event"
        );
        assert!(stream.try_recv().is_err());
        Ok(())
    }

    #[tokio::test]
    async fn a_delivery_past_the_byte_budget_is_refused_until_one_is_taken()
    -> Result<(), Box<dyn std::error::Error>> {
        // Each event costs its payload plus the per-event overhead, so two fit a 4 KiB budget and a third does not.
        let (sender, mut stream) = hook_event_channel_with_budget(8, 4096);
        sender.try_send(stop("first"), 1000)?;
        sender.try_send(stop("second"), 1000)?;
        assert_eq!(sender.try_send(stop("third"), 1000), Err(BUDGET_FULL));
        let taken = stream.recv().await.ok_or("first event")?;
        assert_eq!(taken.session_id(), "first");
        sender.try_send(stop("third"), 1000)?;
        Ok(())
    }
}
