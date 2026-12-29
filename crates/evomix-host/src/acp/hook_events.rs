use tokio::sync::{mpsc, watch};

use crate::acp::hook_overflow::HookOverflow;
use crate::acp::hook_types::{
    InterruptHook, MessageDisplayHook, PostToolUseFailureHook, PostToolUseHook, PreToolUseHook,
    SessionStartHook, StopFailureHook, StopHook, SubagentStartHook, SubagentStopHook,
    UserPromptSubmitHook,
};

/// Non-blocking sender for non-permission hook events; HTTP handlers never await queue capacity.
///
/// Events that do not fit the queue wait in an ordered overflow, so none is dropped or reordered.
/// Only an overflow past its byte cap, or a closed stream, refuses an event: the caller answers
/// HTTP 503 and the fault is reported through the stream's fault watch channel.
#[derive(Clone)]
pub struct HookEventSender {
    pub(crate) sender: mpsc::Sender<HookEvent>,
    pub(crate) fault_tx: watch::Sender<Option<String>>,
    pub(crate) overflow: HookOverflow,
}

impl HookEventSender {
    /// `bytes` is the event's payload size, counted against the overflow cap.
    pub fn try_send(&self, event: HookEvent, bytes: usize) -> Result<(), &'static str> {
        self.overflow.deliver(&self.sender, event, bytes)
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
    pub(crate) receiver: mpsc::Receiver<HookEvent>,
    pub(crate) fault_rx: watch::Receiver<Option<String>>,
}

impl HookEventStream {
    pub async fn recv(&mut self) -> Option<HookEvent> {
        self.receiver.recv().await
    }

    pub fn try_recv(&mut self) -> Result<HookEvent, mpsc::error::TryRecvError> {
        self.receiver.try_recv()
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
    let (sender, receiver) = mpsc::channel(capacity.max(1));
    let (fault_tx, fault_rx) = watch::channel(None);
    (
        HookEventSender {
            sender,
            fault_tx,
            overflow: HookOverflow::default(),
        },
        HookEventStream { receiver, fault_rx },
    )
}
