//! A new size, and what the emulator leaves behind when the window gets wider or narrower.

use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};

use super::{Crashed, Listener, Screen, Size};

impl Screen {
    /// Needs at least two columns: with one, the emulator looks for room for a wide letter forever.
    pub(in crate::terminal) fn resize(&mut self, columns: u16, rows: u16) -> Result<(), Crashed> {
        self.alive()?;
        if (columns, rows) == (self.columns, self.rows) {
            return Ok(());
        }
        self.emulate(|_, term| {
            term.resize(Size::new(columns, rows));
            mark_as_used(term.grid_mut());
            if !term.mode().contains(TermMode::ALT_SCREEN) {
                mark_second_screen(term);
            }
        })?;
        self.columns = columns;
        self.rows = rows;
        if self.is_full_screen() {
            self.clear_halves_at_the_edge();
            self.first_was_resized = true;
        } else {
            self.above.resized(self.term.grid_mut());
        }
        Ok(())
    }

    /// The first screen is back after a new size that it got while nobody could reach it.
    pub(super) fn first_screen_is_back(&mut self) {
        mark_as_used(self.term.grid_mut());
        self.above.resized(self.term.grid_mut());
    }

    /// A second screen that gets narrower can cut a wide letter in half. The next letter in that
    /// place would make the emulator delete the one before it.
    fn clear_halves_at_the_edge(&mut self) {
        let edge = Column(usize::from(self.columns) - 1);
        for row in 0..i32::from(self.rows) {
            let cell = &mut self.term.grid_mut()[Line(row)][edge];
            if cell.flags.contains(Flags::WIDE_CHAR) {
                cell.clear_wide();
            }
        }
    }
}

/// The emulator clears the second screen when a program enters it, so its rows have to be marked
/// before that. On the way there it forgets the position that is saved on the first one.
fn mark_second_screen(term: &mut Term<Listener>) {
    let saved = term.grid().saved_cursor.clone();
    term.swap_alt();
    mark_as_used(term.grid_mut());
    term.swap_alt();
    term.grid_mut().saved_cursor = saved;
}

/// Makes the emulator clear whole rows. After a wider window it takes too few of their cells for
/// used, and the others would keep an old color for good.
fn mark_as_used(grid: &mut Grid<Cell>) {
    for line in grid.topmost_line().0..=grid.bottommost_line().0 {
        // Whoever takes a cell to change it marks the row up to that cell.
        let _ = grid[Line(line)].last_mut();
    }
}
