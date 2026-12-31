//! Claude Code has ended by itself: the driver says so, the server closes the session, and its prompts are refused.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::runtime::Handle;

use crate::acp::session_entry::{SessionEntry, lock};

/// The detail that the server records when a driver ignores a cancel past the fallback.
pub(crate) const IGNORED_CANCEL_DETAIL: &str =
    "the driver ignored the cancel past the fallback, so its session was closed";

/// Lets the driver say that Claude Code has ended by itself.
#[derive(Clone)]
pub struct AgentEnd {
    state: Arc<EndState>,
}

impl std::fmt::Debug for AgentEnd {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("AgentEnd").finish()
    }
}

impl AgentEnd {
    pub(crate) fn new(state: Arc<EndState>) -> Self {
        Self { state }
    }

    /// Claude Code has ended by itself, or the driver is ending it. No further prompt is given to the driver. Only the first call counts.
    ///
    /// A running prompt ends with the error `agent_ended`, and the server sees to it that the client hears of it, also
    /// when the client has stopped that prompt. Without one, or if the prompt ends in another way, the driver says it
    /// with [`UpdateSender::problem`](crate::acp::UpdateSender::problem).
    pub fn ended(&self, detail: impl Into<String>) {
        if !self.state.record(detail.into()) {
            return;
        }
        if let Some(entry) = self.state.entry() {
            entry.on_agent_end();
        }
    }
}

/// What the server keeps about one session's end, shared with the driver's `AgentEnd` handles.
pub(crate) struct EndState {
    runtime: Handle,
    close_deadline: Duration,
    inner: Mutex<EndInner>,
}

#[derive(Default)]
struct EndInner {
    detail: Option<String>,
    entry: Weak<SessionEntry>,
}

impl EndState {
    pub(crate) fn new(runtime: Handle, close_deadline: Duration) -> Self {
        Self {
            runtime,
            close_deadline,
            inner: Mutex::new(EndInner::default()),
        }
    }

    /// Records the first end; `false` for a repeated call, which changes nothing.
    pub(crate) fn record(&self, detail: String) -> bool {
        let mut inner = lock(&self.inner);
        if inner.detail.is_some() {
            return false;
        }
        inner.detail = Some(detail);
        true
    }

    /// Stores the published entry; `true` when the session had already ended, so the entry must act on that end.
    pub(crate) fn attach(&self, entry: &Arc<SessionEntry>) -> bool {
        let mut inner = lock(&self.inner);
        inner.entry = Arc::downgrade(entry);
        inner.detail.is_some()
    }

    fn entry(&self) -> Option<Arc<SessionEntry>> {
        lock(&self.inner).entry.upgrade()
    }

    pub(crate) fn detail(&self) -> Option<String> {
        lock(&self.inner).detail.clone()
    }

    pub(crate) fn close_deadline(&self) -> Duration {
        self.close_deadline
    }

    pub(crate) fn runtime(&self) -> &Handle {
        &self.runtime
    }
}
