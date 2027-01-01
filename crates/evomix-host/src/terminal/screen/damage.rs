//! Which rows have changed since the view last took them, so that it draws only those.

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::term::TermDamage;

use super::Screen;

impl Screen {
    /// The rows that may look different since the last call.
    pub(in crate::terminal) fn take_changed_rows(&mut self) -> Vec<u16> {
        if self.crashed {
            return Vec::new();
        }
        let second_screen = self.is_full_screen();
        if !second_screen {
            // The emulator counts the rows from the top of the view, which `Above` has moved.
            self.term.grid_mut().scroll_display(Scroll::Bottom);
        }
        let changed = match self.term.damage() {
            TermDamage::Full => (0..self.rows).collect(),
            TermDamage::Partial(lines) => lines.map(|line| line.line as u16).collect(),
        };
        self.term.reset_damage();
        if !second_screen {
            self.above.mark(self.term.grid_mut());
        }
        changed
    }
}
