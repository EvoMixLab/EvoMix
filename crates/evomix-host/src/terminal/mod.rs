//! The terminal of an agent: its emulator, the limits on what a program may do, the screen that
//! views draw, and what people type.

mod above;
mod error;
mod filter;
mod frames;
pub(crate) mod input;
mod keyboard;
mod lines;
#[cfg(test)]
mod made_up;
mod program;
mod queue;
mod reports;
mod screen;
mod shared;
mod size;
mod view;
mod waiting;
mod writing;

use std::sync::Arc;

use tokio::sync::watch;

pub use error::{Ended, InputError};
pub use reports::{BlockedBy, Reported, ReportedState};
pub use screen::Screen;
pub use view::View;
pub use writing::Writing;

use crate::pty::Pty;
use program::Task;
use shared::Shared;

/// What the program may do, and how its terminal begins.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub columns: u16,
    pub rows: u16,
    /// How many lines above the screen are kept.
    pub lines_above: usize,
    /// What `Input::LineBreak` sends: `Ctrl+J` for Claude Code, Return for others.
    pub line_break: &'static str,
}

/// The terminal of a session: what is on its screen, and who writes into it. It outlives its
/// program: when the agent starts again, the same views show the new screen. Clones share it.
#[derive(Clone)]
pub struct Terminal {
    shared: Arc<Shared>,
}

impl Terminal {
    pub fn new(options: Options) -> Self {
        Self {
            shared: Arc::new(Shared::new(options)),
        }
    }

    /// Shows this program from now on, until it ends, and passes on what it reports about its
    /// state. The program got the other end of its terminal when it was started. If another one
    /// still runs, its terminal is closed. The screen can be seen a moment before a report that
    /// came with it, so wait for a report with `changed` or `wait_for`.
    pub fn run(&self, program: Pty) -> watch::Receiver<Reported> {
        self.start(program, Screen::new)
    }

    fn start(
        &self,
        program: Pty,
        screen: fn(u16, u16, usize) -> Screen,
    ) -> watch::Receiver<Reported> {
        let mut state = self.shared.state();
        let (columns, rows) = state.size.last();
        let running = state.begin(screen(columns, rows, self.shared.options.lines_above));
        let task = Task::new(Arc::clone(&self.shared), program, running);
        drop(state);
        let reported = task.reported();
        // A terminal that has ended already takes no size, and the task sees its end.
        let _ = task.pty.resize(rows, columns);
        tokio::spawn(task.run());
        self.shared.changed();
        reported
    }

    /// Columns and rows for the next program: those of the last one, and before any view has asked
    /// for a size, those of `Options`.
    pub fn size(&self) -> (u16, u16) {
        self.shared.state().size.last()
    }

    /// Opens a view. It stays open until the `View` is dropped.
    pub fn open(&self) -> View {
        View::new(Arc::clone(&self.shared))
    }

    /// Waits for its turn in the queue and takes the keyboard. As long as the `Writing` exists, what
    /// people type waits. Answers of the terminal to its program still go in, but never in the
    /// middle of `bytes`.
    pub async fn take(&self) -> Writing {
        Writing::begin(Arc::clone(&self.shared)).await
    }

    /// The keys that are not passed on from now on, in place of those of the last call: `Ctrl+Z`
    /// for an agent, and also `Ctrl+S` while a text lies aside that EvoMix has put there.
    pub fn block(&self, keys: &'static [&'static str]) {
        self.shared.state().blocked = keys;
    }

    /// Reads the screen now and after every change, until `read` gives an answer or the program
    /// ends. It only sees finished screens. So after a new size it waits until the program has drawn
    /// again, but at most for a second. `read` must not use the terminal or look at its reports,
    /// because both can wait for it.
    pub async fn watch<T>(&self, read: impl FnMut(&Screen) -> Option<T>) -> Result<T, Ended> {
        let number = self.shared.state().running()?.number;
        self.shared.watch(number, read).await
    }

    /// Light or dark, for programs that ask for the colors of the terminal.
    pub fn set_dark(&self, dark: bool) {
        self.shared.state().set_dark(dark);
    }

    /// The emulator has crashed, so the screen cannot be read any more. The terminal is closed
    /// then, and that ends the program as well.
    pub fn has_crashed(&self) -> bool {
        self.shared.state().has_crashed
    }
}

#[cfg(test)]
mod tests;
