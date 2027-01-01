//! What a terminal shares with its views and with the task of its program.

use std::ops::Range;
use std::sync::{Mutex, MutexGuard, PoisonError};

use evomix_protocol::terminal::{Frame, Line};
use tokio::select;
use tokio::sync::watch;
use tokio::time::Instant;

use super::frames::{Frames, microseconds};
use super::program::{Running, reached};
use super::size::Size;
use super::{Ended, Options, Screen};

pub(super) struct Shared {
    pub options: Options,
    state: Mutex<State>,
    changes: watch::Sender<()>,
}

/// Nobody holds its lock while they wait for something.
pub(super) struct State {
    frames: Frames,
    pub size: Size,
    running: Option<Running>,
    dark: bool,
    /// The keys that are not passed on.
    pub blocked: &'static [&'static str],
    /// The emulator of the last program has crashed.
    pub has_crashed: bool,
    /// How many programs have run so far. Each one is known by its number.
    programs: u64,
    /// The number for the first line that goes out above the next screen.
    pub next_line: u64,
}

impl Shared {
    pub(super) fn new(options: Options) -> Self {
        let size = Size::new(options.columns, options.rows);
        let (columns, rows) = size.last();
        let state = State {
            frames: Frames::new(columns, rows),
            size,
            running: None,
            dark: false,
            blocked: &[],
            has_crashed: false,
            programs: 0,
            next_line: 0,
        };
        Self {
            options,
            state: Mutex::new(state),
            changes: watch::Sender::new(()),
        }
    }

    /// A panic under this lock changes nothing for the others: it comes from a function that only
    /// reads the screen.
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whoever waits for a change calls this first, and then looks at the state.
    pub(super) fn changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    pub(super) fn changed(&self) {
        self.changes.send_replace(());
    }

    #[cfg(test)]
    pub(super) fn listeners(&self) -> usize {
        self.changes.receiver_count()
    }

    /// Reads the finished screens of this program from now on, until `read` gives an answer.
    pub(super) async fn watch<T>(
        &self,
        number: u64,
        mut read: impl FnMut(&Screen) -> Option<T>,
    ) -> Result<T, Ended> {
        let mut changes = self.changes();
        loop {
            let redraws_until = {
                let mut state = self.state();
                let screen = &state.program(number)?.screen;
                let until = screen.redraws_until();
                if until.is_none()
                    && let Some(answer) = read(screen)
                {
                    return Ok(answer);
                }
                until
            };
            select! {
                changed = changes.changed() => changed.map_err(|_| Ended)?,
                () = reached(redraws_until) => {}
            }
        }
    }
}

impl State {
    /// Puts a new program with an empty screen in the place of the last one.
    pub(super) fn begin(&mut self, screen: Screen) -> &Running {
        self.finish();
        // The time helps a view that has slept since before the host has started.
        let mut screen = screen.numbered_from(self.next_line.max(microseconds()));
        screen.set_dark(self.dark);
        // The old screen must not come back if the emulator crashes before any view has asked.
        self.frames.take(&mut screen, false);
        self.has_crashed = false;
        self.programs += 1;
        self.running.insert(Running::new(self.programs, screen))
    }

    /// The program has ended. Its last screen stays, and its task ends if it has not done so yet.
    pub(super) fn finish(&mut self) {
        let Some(mut running) = self.running.take() else {
            return;
        };
        // If this fails, the emulator has crashed, which the next lines see as well.
        let _ = running.screen.give_up_waiting();
        self.frames.end(&mut running.screen);
        self.has_crashed = running.screen.has_crashed();
        self.next_line = running.screen.above().end;
    }

    /// The program that runs.
    pub(super) fn running(&mut self) -> Result<&mut Running, Ended> {
        self.running.as_mut().ok_or(Ended)
    }

    /// The program with this number, as long as it runs.
    pub(super) fn program(&mut self, number: u64) -> Result<&mut Running, Ended> {
        let running = self.running()?;
        (running.number == number).then_some(running).ok_or(Ended)
    }

    /// When `time_has_come` has something to do for this program.
    pub(super) fn next_time(&mut self, number: u64) -> Result<Option<Instant>, Ended> {
        let notice_at = self.program(number)?.keyboard.notice_at();
        let times = [notice_at, self.size.counts_at()];
        Ok(times.into_iter().flatten().min())
    }

    /// Lets the views say that text waits, and gives the screen a new size. The program has to hear
    /// about the size that this returns.
    pub(super) fn time_has_come(&mut self, number: u64) -> Result<Option<(u16, u16)>, Ended> {
        let now = Instant::now();
        // This also keeps the task of an earlier program from taking the size away.
        self.program(number)?.keyboard.notice(now);
        let size = self.size.take(now);
        if let Some((columns, rows)) = size {
            self.program(number)?.screen.resize(columns, rows)?;
        }
        Ok(size)
    }

    /// What is newer than this revision.
    pub(super) fn after(&mut self, revision: u64) -> Option<Frame> {
        if let Some(running) = &mut self.running {
            let text_waits = running.keyboard.text_waits();
            self.frames.take(&mut running.screen, text_waits);
        }
        self.frames.after(revision)
    }

    /// Those of these lines above the screen that can still be read.
    pub(super) fn above(&self, lines: Range<u64>) -> Vec<(u64, Line)> {
        let Some(screen) = self.running.as_ref().map(|running| &running.screen) else {
            return Vec::new();
        };
        let kept = screen.above();
        let wanted = lines.start.max(kept.start)..lines.end.min(kept.end);
        let row = |number| -((kept.end - number) as i32);
        wanted
            .map(|number| (number, screen.line(row(number))))
            .collect()
    }

    pub(super) fn ask_for_size(&mut self, columns: u16, rows: u16) {
        self.size.ask(columns, rows, Instant::now());
        if let Some(running) = &self.running {
            running.ring();
        }
    }

    pub(super) fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
        if let Some(running) = &mut self.running {
            running.screen.set_dark(dark);
        }
    }
}
