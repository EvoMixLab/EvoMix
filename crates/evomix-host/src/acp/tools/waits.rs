//! Waits that end a question when the call or the subagent that it asks about ends.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use agent_client_protocol::v1::schema::ToolCallStatus;
use tokio::sync::oneshot;

use super::{ToolHandle, lock_states};

/// Bounds the waits kept per session. Past it a question stays open until it is answered or expires, even if its
/// call or subagent ends.
pub(crate) const SUBAGENT_WAIT_CAPACITY: usize = 1024;

/// What ends a question besides its answer, a cancel or its expiry: its call's end, or nothing more.
pub(crate) enum CallEnd {
    Watched(oneshot::Receiver<()>),
    Unwatched,
}

impl CallEnd {
    pub(crate) fn watched(receiver: oneshot::Receiver<()>) -> Self {
        Self::Watched(receiver)
    }
}

impl Future for CallEnd {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        match self.get_mut() {
            Self::Watched(receiver) => Pin::new(receiver).poll(context).map(|_| ()),
            Self::Unwatched => Poll::Pending,
        }
    }
}

/// The receiver that is ready at once, because the call has already ended.
fn already_ended() -> CallEnd {
    let (sender, receiver) = oneshot::channel();
    drop(sender);
    CallEnd::watched(receiver)
}

impl ToolHandle {
    /// The wait that ends with the call: it resolves at once when the call has already ended.
    pub(crate) fn watch_call_end(&self, raw_id: &str) -> CallEnd {
        let (ended, receiver) = oneshot::channel();
        let mut guard = lock_states(&self.inner);
        let states = &mut *guard;
        if let Some(canonical) = states.aliases.get(raw_id)
            && let Some(tool) = states.tools.get_mut(canonical)
            && matches!(
                tool.status,
                ToolCallStatus::Pending | ToolCallStatus::InProgress
            )
        {
            tool.ended = Some(ended);
        }
        CallEnd::watched(receiver)
    }

    /// The wait that ends with a subagent's call or with the subagent; it resolves at once when the call has ended.
    ///
    /// The wait is kept only while the session has room for it; without one the question stays open.
    pub(crate) fn watch_subagent_call_end(&self, agent_id: &str, tool_use_id: &str) -> CallEnd {
        if self.inner.pool.is_ended(tool_use_id) {
            return already_ended();
        }
        let (ended, receiver) = oneshot::channel();
        let mut guard = lock_states(&self.inner);
        // Checked again under the lock: an end that came meanwhile has already passed the waits.
        if self.inner.pool.is_ended(tool_use_id) {
            return already_ended();
        }
        if guard.subagent_waits.len() >= SUBAGENT_WAIT_CAPACITY {
            return CallEnd::Unwatched;
        }
        guard
            .subagent_waits
            .push((agent_id.to_owned(), tool_use_id.to_owned(), ended));
        CallEnd::watched(receiver)
    }

    pub(crate) fn end_subagent_call(&self, agent_id: &str, tool_use_id: &str) {
        self.inner.pool.end_subagent_call(agent_id, tool_use_id);
        // Removing a wait drops its sender, which ends the question that waits on the call.
        lock_states(&self.inner)
            .subagent_waits
            .retain(|(_, id, _)| id != tool_use_id);
    }

    pub(crate) fn forget_subagent(&self, agent_id: &str) {
        self.inner.pool.forget_subagent(agent_id);
        lock_states(&self.inner)
            .subagent_waits
            .retain(|(agent, _, _)| agent != agent_id);
    }
}
