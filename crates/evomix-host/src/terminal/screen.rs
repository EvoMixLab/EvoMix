//! The screen of a terminal: the emulator behind its limits, and the numbers of the lines above it.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Line as GridLine;
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use evomix_protocol::terminal::{Cell, Line, Style};
use tokio::time::Instant;

use super::ReportedState;
use super::above::Above;
use super::filter::Filter;
use super::lines::{letter_at, line_of, style_of};
use synchronized::advance;

mod answers;
mod damage;
mod modes;
mod resize;
mod synchronized;

/// The emulator has crashed, and what it kept cannot be read any more.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Crashed;

/// What one read gives back: the answers for the program, and what it says about its state.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Said {
    pub answers: Vec<u8>,
    pub reports: Vec<ReportedState>,
    /// The program wants to know whether somebody understands its reports.
    pub was_asked: bool,
}

/// The emulator of one terminal, with the numbers of the lines above its screen. A view only reads
/// it.
pub struct Screen {
    filter: Filter,
    term: Term<Listener>,
    events: Receiver<Event>,
    parser: Processor,
    above: Above,
    /// The size has changed since the program has left the first screen for the second one.
    first_was_resized: bool,
    /// Since a new size, the emulator makes 1,000 rows if a single one is missing.
    has_spare_rows: bool,
    columns: u16,
    rows: u16,
    title: String,
    first_line: Option<String>,
    drawn: u64,
    sync_since: Option<Instant>,
    last_input: Option<Instant>,
    redraws_until: Option<Instant>,
    dark: bool,
    crashed: bool,
}

/// Passes the events of the emulator to the screen, which takes them after each step.
struct Listener(Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        // Once the screen is gone nobody takes the events, so a failed send needs no action.
        let _ = self.0.send(event);
    }
}

/// The size of the emulator's screen. Without history, its total is the number of rows.
struct Size {
    columns: usize,
    rows: usize,
}

impl Size {
    fn new(columns: u16, rows: u16) -> Self {
        Self {
            columns: usize::from(columns),
            rows: usize::from(rows),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

impl Screen {
    /// A screen of `columns` by `rows` cells that keeps `lines_above` lines above it.
    pub(super) fn new(columns: u16, rows: u16, lines_above: usize) -> Self {
        Self::build(columns, rows, lines_above, false)
    }

    /// Like `new`, with the kitty keyboard protocol, which the emulator can crash with.
    #[cfg(test)]
    pub(super) fn with_kitty_keyboard(columns: u16, rows: u16, lines_above: usize) -> Self {
        Self::build(columns, rows, lines_above, true)
    }

    fn build(columns: u16, rows: u16, lines_above: usize, kitty_keyboard: bool) -> Self {
        let (sender, events) = channel();
        let config = Config {
            scrolling_history: lines_above,
            kitty_keyboard,
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        Self {
            filter: Filter::default(),
            term: Term::new(config, &Size::new(columns, rows), Listener(sender)),
            events,
            parser: Processor::new(),
            above: Above::new(lines_above),
            first_was_resized: false,
            has_spare_rows: false,
            columns,
            rows,
            title: String::new(),
            first_line: None,
            drawn: 0,
            sync_since: None,
            last_input: None,
            redraws_until: None,
            dark: false,
            crashed: false,
        }
    }

    /// The lines that go out above this new screen get their numbers from here on.
    pub(super) fn numbered_from(mut self, number: u64) -> Self {
        self.above.begin_with(number);
        self
    }

    /// Reads what the program wrote. Its answers come first from the filter, then from the
    /// emulator.
    pub(super) fn read(&mut self, bytes: &[u8]) -> Result<Said, Crashed> {
        self.alive()?;
        let passed = self.filter.read(bytes);
        let was_waiting = self.waiting();
        self.emulate(|parser, term| advance(parser, term, &passed.output))?;
        let mut answers = passed.answers;
        answers.extend(self.drain());
        self.after_step(was_waiting, passed.finished_one);
        self.number_lines();
        self.note_first_line();
        Ok(Said {
            answers,
            reports: passed.reports,
            was_asked: passed.was_asked,
        })
    }

    pub(super) fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    pub(super) fn set_last_input(&mut self, at: Instant) {
        self.last_input = Some(at);
    }

    /// A row of the screen, or with a negative number one above it.
    pub(super) fn line(&self, row: i32) -> Line {
        if self.crashed || !self.kept_rows().contains(&row) {
            return Line { runs: Vec::new() };
        }
        line_of(&self.term.grid()[GridLine(row)])
    }

    /// The numbers of the lines above the screen that can be read. Empty on the second screen and
    /// after a crash.
    pub(super) fn above(&self) -> Range<u64> {
        let range = self.above.range();
        if self.crashed || self.is_full_screen() {
            range.end..range.end
        } else {
            range
        }
    }

    pub fn columns(&self) -> u16 {
        self.columns
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// A letter with its style. `None` for the second half of a wide letter, and outside of what is
    /// kept.
    pub fn letter(&self, row: i32, column: u16) -> Option<(char, Style)> {
        if self.crashed || column >= self.columns || !self.kept_rows().contains(&row) {
            return None;
        }
        let cells = &self.term.grid()[GridLine(row)][..];
        let column = usize::from(column);
        let (letter, _) = letter_at(cells, column)?;
        Some((letter, style_of(&cells[column])))
    }

    pub fn cursor(&self) -> Cell {
        let point = self.term.grid().cursor.point;
        Cell {
            column: point.column.0 as u16,
            row: point.line.0 as u16,
        }
    }

    /// The last title that the program has set. EvoMix shows it nowhere.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The first line that this program has written, or the oldest one that is kept if a single
    /// read has pushed it out. What it shows on the second screen does not count.
    pub fn first_line(&self) -> &str {
        self.first_line.as_deref().unwrap_or_default()
    }

    pub fn is_full_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// How many finished screens the program has drawn so far.
    pub fn drawn(&self) -> u64 {
        self.drawn
    }

    /// When a person last pressed a key or a button of the mouse in this terminal, or pasted
    /// something. What waits only counts when it goes in, or somebody who types on would never see
    /// their text.
    pub fn last_input(&self) -> Option<Instant> {
        self.last_input
    }

    /// After a new size, the time that the program has to draw the screen again. Until then, rows
    /// are wrapped anew or cut off, and a box looks as if it were gone.
    pub(super) fn redraws_until(&self) -> Option<Instant> {
        self.redraws_until.filter(|until| *until > Instant::now())
    }

    pub(super) fn has_crashed(&self) -> bool {
        self.crashed
    }

    fn alive(&self) -> Result<(), Crashed> {
        if self.crashed { Err(Crashed) } else { Ok(()) }
    }

    /// The rows of the screen, and with negative numbers those above it.
    fn kept_rows(&self) -> Range<i32> {
        -(self.term.grid().history_size() as i32)..i32::from(self.rows)
    }

    /// Runs one step of the emulator. A panic inside it is the crash of the emulator, and its
    /// message is not kept.
    fn emulate<T>(
        &mut self,
        step: impl FnOnce(&mut Processor, &mut Term<Listener>) -> T,
    ) -> Result<T, Crashed> {
        let (parser, term) = (&mut self.parser, &mut self.term);
        match catch_unwind(AssertUnwindSafe(|| step(parser, term))) {
            Ok(value) => Ok(value),
            Err(_) => {
                self.crashed = true;
                Err(Crashed)
            }
        }
    }

    /// Gives the lines that went out their numbers. The second screen has none.
    fn number_lines(&mut self) {
        if self.is_full_screen() {
            return;
        }
        if std::mem::take(&mut self.first_was_resized) {
            self.above.resized(self.term.grid_mut());
        } else {
            self.above.after_read(self.term.grid_mut());
        }
        // From here on, no row is missing any more.
        if self.has_spare_rows && self.above.is_full() {
            self.term.grid_mut().truncate();
            self.has_spare_rows = false;
        }
    }

    /// Remembers the first line with text, once the cursor stands below it, so that clearing the
    /// screen keeps it. A single read can already have pushed it above the screen.
    fn note_first_line(&mut self) {
        if self.first_line.is_some() || self.is_full_screen() {
            return;
        }
        let mut above_cursor = self.kept_rows().start..i32::from(self.cursor().row);
        self.first_line = above_cursor.find_map(|row| {
            let runs = self.line(row).runs;
            let text: String = runs.iter().map(|run| run.text.as_str()).collect();
            (!text.is_empty()).then_some(text)
        });
    }
}

#[cfg(test)]
mod tests;
