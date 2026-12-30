//! One running turn: who it waits for, and what a message may say.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use agent_client_protocol::v1::schema::ContentBlock;
use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::acp::turn::{TurnEndSignal, format_prompt_text};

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

/// The text sent to Claude Code for one prompt, or why the message is refused.
pub(crate) fn prompt_text(blocks: &[ContentBlock]) -> Result<String, DriverError> {
    let text = format_prompt_text(blocks);
    let start = text.trim_start();
    if start.starts_with('!') {
        return Err(DriverError::invalid_params(
            "A message that starts with ! would run as a shell command in Claude Code. Remove the ! to send it as a message.",
        ));
    }
    if is_slash_command(start) {
        return Err(DriverError::invalid_params(
            "A message that starts with a slash command is not supported yet. Send it as plain text without the command.",
        ));
    }
    Ok(text)
}

/// Whether Claude Code would take this text as one of its own slash commands.
fn is_slash_command(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('/') else {
        return false;
    };
    let name_end = rest
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, ':' | '_' | '-'))
        })
        .unwrap_or(rest.len());
    name_end > 0
        && rest[name_end..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
}
