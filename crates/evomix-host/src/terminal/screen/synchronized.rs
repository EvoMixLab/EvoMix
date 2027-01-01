//! The end of a marked screen (synchronized output, mode 2026) may come late or never, so the wait
//! for it is bounded.

use std::time::Duration;

use alacritty_terminal::term::Term;
use alacritty_terminal::vte::ansi::Processor;
use tokio::time::Instant;

use super::{Crashed, Listener, Said, Screen};

/// The longest wait for the end of a marked screen.
const SYNC_WAIT: Duration = Duration::from_millis(150);
/// The longest marked screen. The emulator would take 2 MiB at once, and that can take a minute.
const MARKED_LIMIT: usize = 64 << 10;

/// Hands output to the emulator, and gives up on a marked screen that is too long.
pub(super) fn advance(parser: &mut Processor, term: &mut Term<Listener>, output: &[u8]) {
    parser.advance(term, output);
    if parser.sync_bytes_count() > MARKED_LIMIT {
        parser.stop_sync(term);
    }
}

impl Screen {
    /// When the end of a marked screen is given up on: 150 ms after its beginning. `None` outside
    /// of one.
    pub(in crate::terminal) fn deadline(&self) -> Option<Instant> {
        self.sync_since.map(|since| since + SYNC_WAIT)
    }

    /// Gives up on the end of a marked screen, so that what there is counts.
    pub(in crate::terminal) fn give_up_waiting(&mut self) -> Result<Said, Crashed> {
        self.alive()?;
        if !self.waiting() {
            return Ok(Said::default());
        }
        self.emulate(|parser, term| parser.stop_sync(term))?;
        let answers = self.drain();
        self.sync_since = None;
        self.count_screen();
        self.number_lines();
        self.note_first_line();
        Ok(Said {
            answers,
            ..Said::default()
        })
    }

    /// Whether the emulator stands inside a marked screen. It never gives up by itself, although it
    /// sets a time.
    pub(super) fn waiting(&self) -> bool {
        self.parser.sync_timeout().sync_timeout().is_some()
    }

    /// Starts or ends the wait after one read, and counts a drawn screen when a marked one ends or
    /// an unmarked one is read.
    pub(super) fn after_step(&mut self, was_waiting: bool, finished: bool) {
        let waiting = self.waiting();
        if waiting && (!was_waiting || finished) {
            self.sync_since = Some(Instant::now());
        }
        if !waiting {
            self.sync_since = None;
        }
        if !waiting || finished {
            self.count_screen();
        }
    }

    fn count_screen(&mut self) {
        self.drawn += 1;
        self.redraws_until = None;
    }
}
