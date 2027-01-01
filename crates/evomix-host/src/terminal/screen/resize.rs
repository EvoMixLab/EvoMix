//! A new size, and what the emulator leaves behind when the window gets wider or narrower.

use std::time::Duration;

use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::{Cell, Flags};
use tokio::time::Instant;

use super::{Crashed, Listener, Screen, Size};

/// Long enough for a program on a busy computer. Some never draw again by themselves.
const REDRAW: Duration = Duration::from_secs(1);

impl Screen {
    /// Needs at least two columns: with one, the emulator looks for room for a wide letter forever.
    pub(in crate::terminal) fn resize(&mut self, columns: u16, rows: u16) -> Result<(), Crashed> {
        self.alive()?;
        if (columns, rows) == (self.columns, self.rows) {
            return Ok(());
        }
        self.emulate(|_, term| {
            term.resize(Size::new(columns, rows));
            clean_up(term.grid_mut());
            clean_up_other_screen(term);
        })?;
        self.has_spare_rows = true;
        self.columns = columns;
        self.rows = rows;
        self.redraws_until = Some(Instant::now() + REDRAW);
        if self.is_full_screen() {
            self.clear_halves_at_the_edge();
            self.first_was_resized = true;
        } else {
            self.above.resized(self.term.grid_mut());
        }
        Ok(())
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

/// Removes the spare rows, and makes the emulator clear whole rows from now on. After a wider
/// window it takes too few of their cells for used, and the others would keep an old color for
/// good.
fn clean_up(grid: &mut Grid<Cell>) {
    grid.truncate();
    for line in grid.topmost_line().0..=grid.bottommost_line().0 {
        // Whoever takes a cell to change it marks the row up to that cell.
        let _ = grid[Line(line)].last_mut();
    }
}

/// The same for the screen that is not shown. The emulator only gives access to it by changing over
/// to it, which clears the second screen and forgets the position that is saved on the first one.
/// So the screen that is shown is put aside for that time.
fn clean_up_other_screen(term: &mut Term<Listener>) {
    let shown = std::mem::replace(term.grid_mut(), Grid::new(1, 1, 0));
    term.swap_alt();
    clean_up(term.grid_mut());
    term.swap_alt();
    *term.grid_mut() = shown;
}
