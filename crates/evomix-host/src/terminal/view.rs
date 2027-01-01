//! One place where a terminal is shown, on this Mac or on a phone.

use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use evomix_protocol::terminal::{Frame, Input, Line, MouseAction};
use tokio::time::{Instant, sleep_until};

use super::InputError;
use super::input::bytes;
use super::program::Running;
use super::shared::Shared;

/// The shortest time between two frames of a view.
const PACE: Duration = Duration::from_millis(16);

pub struct View {
    shared: Arc<Shared>,
    own: Mutex<Own>,
}

#[derive(Default)]
struct Own {
    /// The size that fits into this view, once it has said so.
    size: Option<(u16, u16)>,
    last_frame: Option<Instant>,
}

impl View {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            own: Mutex::default(),
        }
    }

    /// Waits for something newer than this revision and returns it. With 0 it returns the whole
    /// screen at once.
    pub async fn after(&self, revision: u64) -> Frame {
        let mut changes = self.shared.changes();
        let last_frame = self.own().last_frame;
        if let Some(last) = last_frame.filter(|_| revision > 0) {
            sleep_until(last + PACE).await;
        }
        loop {
            let frame = self.shared.state().after(revision);
            if let Some(frame) = frame {
                self.own().last_frame = Some(Instant::now());
                return frame;
            }
            // This cannot fail, because the other end lives as long as the view.
            let _ = changes.changed().await;
        }
    }

    /// Lines above the screen, with their numbers. Those that are gone are missing.
    pub fn above(&self, lines: Range<u64>) -> Vec<(u64, Line)> {
        self.shared.state().above(lines)
    }

    /// Puts what a person does into the queue. An error if there is no room, or if the program has
    /// ended.
    pub fn input(&self, input: Input) -> Result<(), InputError> {
        // Locked before the size is read, or a key could bring back the one before a new size.
        let mut state = self.shared.state();
        let input = without(state.blocked, input);
        if is_used(&input)
            && let Some((columns, rows)) = self.own().size
        {
            state.ask_for_size(columns, rows);
        }
        let running = state.running()?;
        let waits = running.keyboard.keep(&input)?;
        if !waits {
            self.pass_on(running, &input)?;
        }
        running.ring();
        drop(state);
        if waits {
            // The other views show as well whether text waits.
            self.shared.changed();
        }
        Ok(())
    }

    /// Puts something that does not have to wait into the queue.
    fn pass_on(&self, running: &mut Running, input: &Input) -> Result<(), InputError> {
        if let Input::Paste(text) = input {
            // Cleaning 100 MB would hold up everybody for seconds.
            running.queue.has_room(text.len())?;
        }
        let bytes = bytes(input, &running.screen, self.shared.options.line_break);
        if !bytes.is_empty() {
            running.queue.add_typed(bytes)?;
        }
        if is_used(input) {
            running.screen.set_last_input(Instant::now());
        }
        Ok(())
    }

    /// The size that fits into this view. The latest call of any view counts, at once or after a
    /// short wait.
    pub fn resize(&self, columns: u16, rows: u16) {
        let mut state = self.shared.state();
        self.own().size = Some((columns, rows));
        state.ask_for_size(columns, rows);
    }

    fn own(&self) -> MutexGuard<'_, Own> {
        self.own.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What is left of the keys when some of them are not passed on. With Option they have an Escape in
/// front, which alone would be another key.
fn without(blocked: &[&str], input: Input) -> Input {
    let Input::Keys(mut keys) = input else {
        return input;
    };
    for key in blocked {
        keys = keys.replace(&format!("\x1b{key}"), "").replace(key, "");
    }
    Input::Keys(keys)
}

/// Whether somebody works in the view, and does not only look at it.
fn is_used(input: &Input) -> bool {
    match input {
        Input::Mouse { action, .. } => matches!(action, MouseAction::Press(_)),
        Input::Keys(_) | Input::LineBreak | Input::Paste(_) => true,
    }
}
