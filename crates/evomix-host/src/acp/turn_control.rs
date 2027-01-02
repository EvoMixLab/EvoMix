use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::acp::session_entry::lock;

/// Driver-side state of a turn, under one lock so prompt start, cancel and prompt end order against each other.
#[derive(Default)]
pub(crate) struct DriverPrompt {
    pub(crate) running: bool,
    /// A cancel accepted while the prompt ran; the prompt ends only after the caller has awaited it.
    pub(crate) pending_cancel: Option<JoinHandle<()>>,
}

pub(crate) struct TurnControl {
    pub cancel_tx: watch::Sender<bool>,
    pub cancel_started: AtomicBool,
    /// Whether the client has cancelled the turn or closed the session. The server also cancels turns by itself.
    pub stopped_by_client: AtomicBool,
    /// Orders prompt start against cancel, so the driver only receives cancel for a prompt it was given.
    pub(crate) driver: Mutex<DriverPrompt>,
}

impl TurnControl {
    /// Starts the driver prompt unless cancel already arrived; the prompt is created before cancel can see it running.
    pub fn start_driver_prompt<F>(&self, start: impl FnOnce() -> F) -> Option<F> {
        let mut driver = lock(&self.driver);
        if *self.cancel_tx.borrow() {
            return None;
        }
        let prompt = start();
        driver.running = true;
        Some(prompt)
    }

    /// Ends the prompt when no cancel is in flight; otherwise returns that cancel for the caller to await first.
    pub fn finish_driver_prompt(&self) -> Option<JoinHandle<()>> {
        let mut driver = lock(&self.driver);
        if let Some(cancel) = driver.pending_cancel.take() {
            return Some(cancel);
        }
        driver.running = false;
        None
    }
}
