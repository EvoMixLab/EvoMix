//! The numbers of the lines above the screen. The emulator does not count the lines that go out,
//! and it moves lines around without copying them. So the address of the newest line above the
//! screen tells where it is after the next read.

use std::ops::Range;

use alacritty_terminal::grid::{Dimensions, Grid, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Cell;

#[derive(Debug)]
pub(super) struct Above {
    /// How many lines the emulator keeps. Its display offset cannot count any further.
    keep: usize,
    /// The number of the oldest line that is kept.
    start: u64,
    /// The number that the next line to go out gets.
    end: u64,
    /// The address of the newest line above the screen, as of the last read.
    newest: usize,
    /// The second screen was resized, so the numbers are new once the first screen is back.
    wrapped: bool,
}

impl Above {
    pub(super) fn new(keep: usize) -> Self {
        Self {
            keep,
            start: 0,
            end: 0,
            newest: 0,
            wrapped: false,
        }
    }

    pub(super) fn range(&self) -> Range<u64> {
        self.start..self.end
    }

    /// After a read on the first screen.
    pub(super) fn after_read(&mut self, grid: &mut Grid<Cell>) {
        if std::mem::take(&mut self.wrapped) || self.start == self.end {
            return self.renumber(grid);
        }
        let size = grid.history_size();
        let offset = grid.display_offset();
        if offset >= self.keep {
            return self.renumber(grid);
        }
        let found =
            (1..=offset.min(size)).find(|&count| place(grid, -(count as i32)) == self.newest);
        match found {
            Some(count) => {
                self.end += count as u64 - 1;
                self.start = self.end - size as u64;
                self.mark(grid);
            }
            // The lines were cleared.
            None => self.renumber(grid),
        }
    }

    /// After a new size. On the second screen the numbers wait until the first one is back.
    pub(super) fn resized(&mut self, grid: &mut Grid<Cell>, second_screen: bool) {
        if second_screen {
            self.wrapped = true;
        } else {
            self.renumber(grid);
        }
    }

    /// Scrolls the view one line up, so that the emulator counts the lines that go out from here,
    /// and remembers the newest line.
    pub(super) fn mark(&mut self, grid: &mut Grid<Cell>) {
        grid.scroll_display(Scroll::Bottom);
        grid.scroll_display(Scroll::Delta(1));
        self.newest = if grid.history_size() > 0 {
            place(grid, -1)
        } else {
            0
        };
    }

    /// Every line above the screen gets a new number, because the first ones can no longer be told
    /// apart.
    fn renumber(&mut self, grid: &mut Grid<Cell>) {
        self.start = self.end;
        self.end += grid.history_size() as u64;
        self.mark(grid);
    }
}

/// The address of the first cell of a line. It stays the same while the line keeps its cells.
fn place(grid: &Grid<Cell>, line: i32) -> usize {
    std::ptr::from_ref(&grid[Line(line)][Column(0)]) as usize
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::term::{Config, Term, TermMode};
    use alacritty_terminal::vte::ansi::Processor;
    use evomix_protocol::terminal::Line;
    use fastrand::Rng;

    use crate::terminal::Screen;
    use crate::terminal::made_up::piece;

    struct Size(usize, usize);

    impl Dimensions for Size {
        fn total_lines(&self) -> usize {
            self.1
        }

        fn screen_lines(&self) -> usize {
            self.1
        }

        fn columns(&self) -> usize {
            self.0
        }
    }

    fn text(line: &Line) -> String {
        line.runs.iter().map(|run| run.text.as_str()).collect()
    }

    #[test]
    fn every_line_that_goes_out_is_counted() {
        for seed in 0..500 {
            let mut rng = Rng::with_seed(seed);
            let mut screen = Screen::new(40, 10, 1000);
            let config = Config {
                scrolling_history: 1_000_000,
                ..Config::default()
            };
            let mut reference = Term::new(config, &Size(40, 10), VoidListener);
            let mut parser: Processor = Processor::new();
            let mut number = 0;
            for _ in 0..60 {
                let bytes = piece(&mut rng, &mut number, false, seed.is_multiple_of(3));
                let mut rest = bytes.as_slice();
                while !rest.is_empty() {
                    let (now, later) = rest.split_at(1 + rng.usize(..rest.len()));
                    assert!(screen.read(now).is_ok(), "seed {seed}");
                    parser.advance(&mut reference, now);
                    rest = later;
                    if !reference.mode().contains(TermMode::ALT_SCREEN) {
                        let counted = reference.grid().history_size() as u64;
                        assert_eq!(screen.above().end, counted, "seed {seed}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_number_never_stands_for_two_texts() {
        // The 500 seeds run on four threads, so the test takes about a quarter of the time.
        std::thread::scope(|scope| {
            for first in 0..4 {
                scope.spawn(move || (first..500).step_by(4).for_each(numbers_hold_for));
            }
        });
    }

    fn numbers_hold_for(seed: u64) {
        let mut rng = Rng::with_seed(seed + 10_000);
        let mut screen = Screen::new(40, 10, 1000);
        let mut number = 0;
        let mut known: HashMap<u64, String> = HashMap::new();
        let mut last_end = 0;
        for _ in 0..60 {
            if rng.u64(..12) == 0 {
                let (columns, rows) = (20 + rng.u16(..60), 5 + rng.u16(..20));
                assert!(screen.resize(columns, rows).is_ok(), "seed {seed}");
            }
            let bytes = piece(&mut rng, &mut number, true, seed.is_multiple_of(3));
            let mut rest = bytes.as_slice();
            while !rest.is_empty() {
                let (now, later) = rest.split_at(1 + rng.usize(..rest.len()));
                assert!(screen.read(now).is_ok(), "seed {seed}");
                rest = later;
                let above = screen.above();
                assert!(above.end >= last_end, "seed {seed}");
                last_end = above.end;
                // A mistake moves all of the lines, so it shows in some of them as well.
                let compared = |number: &u64| number.is_multiple_of(16) || number + 20 > above.end;
                for line_number in above.clone().filter(compared) {
                    let back = (above.end - line_number) as i32;
                    let now = text(&screen.line(-back));
                    match known.get(&line_number) {
                        Some(before) => assert!(*before == now, "seed {seed}"),
                        None => {
                            known.insert(line_number, now);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_last_1000_lines_stay() {
        let mut screen = Screen::new(40, 10, 1000);
        let output: String = (1..=3000)
            .map(|number| format!("line {number}\r\n"))
            .collect();
        for bytes in output.as_bytes().chunks(4096) {
            assert!(screen.read(bytes).is_ok());
        }
        let above = screen.above();
        assert_eq!(above.end - above.start, 1000);
        let top = text(&screen.line(0));
        let top_number: u64 = top.trim_start_matches("line ").parse().unwrap_or(0);
        let last = text(&screen.line(-1));
        assert!(last == format!("line {}", top_number.saturating_sub(1)));
    }

    #[test]
    fn a_short_history_is_counted_as_well() {
        for seed in 0..10 {
            let mut rng = Rng::with_seed(seed);
            let mut screen = Screen::new(40, 10, 30);
            let mut known: HashMap<u64, String> = HashMap::new();
            for read in 0..15 {
                // The emulator uses its rows again after about 1,000 lines.
                let lines = rng.usize(..1500);
                let output: String = (0..lines)
                    .map(|line| format!("{read}.{line}\r\n"))
                    .collect();
                assert!(screen.read(output.as_bytes()).is_ok(), "seed {seed}");
                let above = screen.above();
                for number in above.clone() {
                    let now = text(&screen.line(-((above.end - number) as i32)));
                    let before = known.insert(number, now.clone());
                    assert!(before.is_none_or(|before| before == now), "seed {seed}");
                }
            }
        }
    }
}
