//! Reports the first hook fault of a session to a client that asked, unless a prompt says it.

use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::acp::error::redact_hook_urls;
use crate::acp::outgoing::UpdateSender;
use crate::acp::session_entry::lock;

/// Decides when the hook fault of a session is reported: a prompt that runs says it or reports it after its answer.
pub(crate) struct FaultNotice {
    faults: watch::Receiver<Option<String>>,
    state: Mutex<NoticeState>,
}

#[derive(Default)]
struct NoticeState {
    /// Prompts whose answer is not queued yet.
    prompts_open: usize,
    /// A prompt has answered with the fault, which is then said.
    said: bool,
    /// The notice has been handed over, so it is sent once per session.
    sent: bool,
}

impl FaultNotice {
    pub(crate) fn new(faults: watch::Receiver<Option<String>>) -> Self {
        Self {
            faults,
            state: Mutex::new(NoticeState::default()),
        }
    }

    pub(crate) fn prompt_started(&self) {
        lock(&self.state).prompts_open += 1;
    }

    /// Returns the reason to report once a prompt's answer is queued, if no prompt is left to say the fault.
    pub(crate) fn prompt_answered(&self, said_fault: bool) -> Option<String> {
        let mut state = lock(&self.state);
        state.prompts_open -= 1;
        state.said |= said_fault;
        self.due(&mut state)
    }

    /// Returns the reason to report when the fault is seen, unless a running prompt will say it or report it.
    pub(crate) fn fault_seen(&self) -> Option<String> {
        let mut state = lock(&self.state);
        self.due(&mut state)
    }

    fn due(&self, state: &mut NoticeState) -> Option<String> {
        if state.prompts_open > 0 || state.said || state.sent {
            return None;
        }
        let reason = self.faults.borrow().clone()?;
        state.sent = true;
        Some(redact_hook_urls(&reason))
    }
}

/// Waits for the first hook fault, and ends at once when the session closes or its hook stream is gone.
pub(crate) async fn watch_fault(
    notice: Arc<FaultNotice>,
    mut faults: watch::Receiver<Option<String>>,
    mut closing: watch::Receiver<bool>,
    updates: UpdateSender,
) {
    loop {
        if *closing.borrow_and_update() {
            return;
        }
        if faults.borrow_and_update().is_some() {
            break;
        }
        tokio::select! {
            changed = closing.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            changed = faults.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
    if let Some(detail) = notice.fault_seen() {
        send_notice(&updates, detail).await;
    }
}

/// Queues the notice; a failure means the connection has gone, which the caller cannot act on.
pub(crate) async fn send_notice(updates: &UpdateSender, detail: String) {
    if let Err(error) = updates.problem("hook_fault", detail).await {
        tracing::warn!(%error, "hook_fault notice not sent");
    }
}
