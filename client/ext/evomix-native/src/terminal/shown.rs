//! What nsh draws of a terminal. It emulates nothing: the host has done that, and sends what has
//! changed.

use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use evomix_host::terminal::View;
use evomix_protocol::terminal::{Cell, Frame, Line, Wants};
use nsh_base::{
    TerminalCursor, TerminalEmulator, TerminalEmulatorEvent, TerminalLine, TerminalModes,
    TerminalRun, TerminalSize,
};
use nsh_core::prelude::*;
use unicode_width::UnicodeWidthChar;

use super::colors::Palette;

/// How many lines may be empty because the host no longer has them. With millions of lines nsh
/// could not say exactly any more where each of them is.
const GONE: u64 = 10_000;

/// Gives a line above the screen by its number, as long as the host has it.
type ReadAbove = Box<dyn Fn(u64) -> Option<Line>>;

/// nsh counts all lines from the oldest one, and the host gives a number to each line above the
/// screen. This has the whole screen and knows which line is which.
pub(super) struct Shown {
    /// All frames so far, put together.
    frame: Frame,
    /// The number of the line that is the first one for nsh.
    first: u64,
    read_above: ReadAbove,
}

impl Shown {
    pub fn of(window: Arc<View>) -> Self {
        Self::new(move |number| {
            let mut lines = window.above(number..number + 1);
            lines.pop().map(|(_, line)| line)
        })
    }

    /// Shows nothing before the first frame.
    fn new(read_above: impl Fn(u64) -> Option<Line> + 'static) -> Self {
        let size = TerminalSize::default();
        let nothing = Frame {
            revision: 0,
            columns: size.cols,
            rows: size.rows,
            changed: Vec::new(),
            cursor: None,
            input: Cell { column: 0, row: 0 },
            above: 0..0,
            wants: Wants::default(),
            text_waits: false,
            ended: false,
        };
        Self {
            frame: nothing,
            first: 0,
            read_above: Box::new(read_above),
        }
    }

    /// The revision of the last frame, and whether text has waited then.
    pub fn last(&self) -> (u64, bool) {
        (self.frame.revision, self.frame.text_waits)
    }

    /// Puts a newer frame on top. Somebody who has scrolled up keeps the line that they look at, or
    /// at least their place when all lines have new numbers. Only after many more lines they are
    /// back at the end.
    pub fn take(&mut self, newer: Frame) {
        let (known, above) = (&self.frame.above, &newer.above);
        let are_others = above.start >= known.end || above.start < self.first;
        if above.is_empty() {
            self.first = above.end;
        } else if are_others {
            let places = (known.end - self.first).max(above.end - above.start);
            self.first = above.end - places;
        }
        if above.start - self.first > GONE {
            self.first = above.start;
        }
        self.frame.update(newer);
    }

    pub fn wants(&self) -> Wants {
        self.frame.wants
    }

    /// The cell of the screen in this line and column, or the next one at its edge.
    pub fn cell(&self, line: i64, column: i64) -> Cell {
        let row = line - self.line_count() as i64 + i64::from(self.frame.rows);
        let within = |place: i64, count: u16| {
            let last = i64::from(count.saturating_sub(1));
            place.clamp(0, last) as u16
        };
        Cell {
            column: within(column, self.frame.columns),
            row: within(row, self.frame.rows),
        }
    }

    /// The address of the link in this place, and the columns with its text.
    pub fn link(&self, line: usize, column: usize) -> Option<(String, Range<usize>)> {
        let line = self.line(line)?;
        let mut columns = 0..0;
        let mut address = None;
        for run in &line.runs {
            if run.link != address {
                if columns.contains(&column) {
                    break;
                }
                columns.start = columns.end;
                address.clone_from(&run.link);
            }
            let letters = run.text.chars();
            columns.end += letters.filter_map(UnicodeWidthChar::width).sum::<usize>();
        }
        let address = address.filter(|_| columns.contains(&column))?;
        Some((address, columns))
    }

    pub fn line_count(&self) -> usize {
        (self.frame.above.end - self.first) as usize + usize::from(self.frame.rows)
    }

    /// `None` for a line that the host no longer has.
    fn line(&self, index: usize) -> Option<Cow<'_, Line>> {
        let number = self.first + index as u64;
        let above = &self.frame.above;
        if above.contains(&number) {
            return (self.read_above)(number).map(Cow::Owned);
        }
        let row = number.checked_sub(above.end)?;
        let rows = &self.frame.changed;
        let place = rows.binary_search_by_key(&row, |(known, _)| u64::from(*known));
        place.ok().map(|place| Cow::Borrowed(&rows[place].1))
    }
}

/// `Shown` as the emulator of nsh.
#[derive(Clone)]
pub(super) struct Drawn {
    pub shown: Rc<RefCell<Shown>>,
    /// Read for every line, so nsh draws them again when the app becomes light or dark.
    pub palette: Memo<Palette>,
}

impl TerminalEmulator for Drawn {
    fn feed(&mut self, _bytes: &[u8]) {}

    fn resize(&mut self, _size: TerminalSize) {}

    fn line_count(&self) -> usize {
        self.shown.borrow().line_count()
    }

    fn line(&self, index: usize) -> TerminalLine {
        let palette = self.palette.get();
        let shown = self.shown.borrow();
        let Some(line) = shown.line(index) else {
            return TerminalLine::default();
        };
        let runs = line.runs.iter().map(|run| {
            let mut style = palette.draw(&run.style);
            style.underline |= run.link.is_some();
            TerminalRun::new(run.text.as_str(), style)
        });
        TerminalLine::new(runs.collect())
    }

    fn screen_size(&self) -> Option<TerminalSize> {
        let shown = self.shown.borrow();
        Some(TerminalSize::new(shown.frame.columns, shown.frame.rows))
    }

    fn cursor(&self) -> Option<TerminalCursor> {
        let shown = self.shown.borrow();
        let cursor = shown.frame.cursor.filter(|_| !shown.frame.ended);
        cursor.map(at)
    }

    fn cursor_position(&self) -> TerminalCursor {
        at(self.shown.borrow().frame.input)
    }

    fn take_events(&mut self) -> Vec<TerminalEmulatorEvent> {
        Vec::new()
    }

    fn modes(&self) -> TerminalModes {
        let mut modes = TerminalModes::default();
        modes.application_cursor = self.shown.borrow().frame.wants.application_arrows;
        // So that pasted text can be told apart from keys. The host decides what the program gets.
        modes.bracketed_paste = true;
        modes
    }
}

fn at(cell: Cell) -> TerminalCursor {
    let mut cursor = TerminalCursor::default();
    cursor.col = cell.column;
    cursor.row = cell.row;
    cursor
}

#[cfg(test)]
mod tests {
    use evomix_protocol::terminal::{Run, Style};

    use super::*;

    fn line(text: String) -> Line {
        let run = Run {
            text,
            style: Style::default(),
            link: None,
        };
        Line { runs: vec![run] }
    }

    /// A whole screen of 50 rows. They have the numbers after those of the lines above.
    fn frame(above: Range<u64>) -> Frame {
        let rows = (0..50).map(|row| (row, line(format!("row {row}"))));
        Frame {
            rows: 50,
            changed: rows.collect(),
            above,
            ..Shown::new(|_| None).frame
        }
    }

    /// The host has every line that the newest frame names.
    fn shown() -> Shown {
        Shown::new(|number| Some(line(format!("line {number}"))))
    }

    fn text(shown: &Shown, index: usize) -> Option<String> {
        let line = shown.line(index)?;
        Some(line.runs.iter().map(|run| run.text.as_str()).collect())
    }

    /// The number of lines, and the texts of the first one, of this one and of the last one.
    fn look(shown: &Shown, index: usize) -> (usize, [Option<String>; 3]) {
        let count = shown.line_count();
        let texts = [0, index, count - 1].map(|index| text(shown, index));
        (count, texts)
    }

    fn some<const COUNT: usize>(texts: [&str; COUNT]) -> [Option<String>; COUNT] {
        texts.map(|text| (!text.is_empty()).then(|| text.to_owned()))
    }

    #[test]
    fn newer_lines_come_after_the_known_ones_and_those_that_are_gone_are_empty() {
        let mut shown = shown();
        shown.take(frame(0..1000));
        let expected = some(["line 0", "line 999", "row 49"]);
        assert_eq!(look(&shown, 999), (1050, expected));
        shown.take(frame(1500..2500));
        // More lines than are kept came at once. Nobody knows any of the ones before.
        let expected = some(["line 1500", "line 1999", "row 49"]);
        assert_eq!(look(&shown, 499), (1050, expected));
        shown.take(frame(2000..3000));
        let expected = some(["", "line 2000", "row 49"]);
        assert_eq!(look(&shown, 500), (1550, expected));
    }

    #[test]
    fn lines_with_new_numbers_take_the_places_of_the_old_ones() {
        let mut shown = shown();
        shown.take(frame(0..1000));
        shown.take(frame(500..1500));
        assert_eq!(shown.line_count(), 1550);
        // A new size: all lines were wrapped again, and there are fewer of them now.
        shown.take(frame(5000..5900));
        let expected = some(["", "line 5000", "row 49"]);
        assert_eq!(look(&shown, 600), (1550, expected));
        // And now there are more of them than places.
        shown.take(frame(9000..10_600));
        let expected = some(["line 9000", "line 10599", "row 49"]);
        assert_eq!(look(&shown, 1599), (1650, expected));
    }

    #[test]
    fn at_most_10_000_lines_are_empty() {
        let mut shown = shown();
        for start in (0..=10_000).step_by(500) {
            shown.take(frame(start..start + 1000));
        }
        let expected = some(["", "line 10000", "row 49"]);
        assert_eq!(look(&shown, 10_000), (11_050, expected));
        shown.take(frame(10_001..11_001));
        let expected = some(["line 10001", "line 11000", "row 49"]);
        assert_eq!(look(&shown, 999), (1050, expected));
    }

    #[test]
    fn it_begins_again_when_nothing_is_above_the_screen() {
        let mut shown = shown();
        assert_eq!(shown.line_count(), 24, "before the first frame");
        assert_eq!(text(&shown, 0), None);
        shown.take(frame(700..1500));
        assert_eq!(shown.line_count(), 850);
        // The second screen has nothing above it, and behind it the first one is as it was.
        shown.take(frame(1500..1500));
        let expected = some(["row 0", "row 7", "row 49"]);
        assert_eq!(look(&shown, 7), (50, expected));
        shown.take(frame(700..1500));
        let expected = some(["line 700", "line 1499", "row 49"]);
        assert_eq!(look(&shown, 799), (850, expected));
    }

    #[test]
    fn a_line_and_a_column_are_a_cell_of_the_screen() {
        let mut shown = shown();
        shown.take(frame(0..1000));
        let last = Cell {
            column: 79,
            row: 49,
        };
        let cases = [
            ((1000, 0), Cell { column: 0, row: 0 }),
            ((1049, 79), last),
            ((1012, 5), Cell { column: 5, row: 12 }),
            ((999, -1), Cell { column: 0, row: 0 }),
            ((-5, 3), Cell { column: 3, row: 0 }),
            ((1050, 80), last),
        ];
        for ((line, column), cell) in cases {
            assert_eq!(shown.cell(line, column), cell, "{line}, {column}");
        }
    }

    #[test]
    fn a_link_has_all_its_columns() {
        let run = |text: &str, link: Option<&str>, bold| Run {
            text: text.to_owned(),
            style: Style {
                bold,
                ..Style::default()
            },
            link: link.map(str::to_owned),
        };
        let (one, two) = (Some("https://a.example"), Some("https://b.example"));
        let runs = vec![
            run("\u{4f60} ", None, false),
            run("so", one, false),
            run("me\u{301}\u{597d}", one, true),
            run("x", two, false),
            run(" y", None, false),
        ];
        let shown = Shown::new(move |_| Some(Line { runs: runs.clone() }));
        let mut shown = shown;
        shown.take(frame(0..10));
        for column in 0..12 {
            let expected = match column {
                3..=8 => Some((one, 3..9)),
                9 => Some((two, 9..10)),
                _ => None,
            };
            let expected = expected.and_then(|(link, columns)| Some((link?.to_owned(), columns)));
            assert_eq!(shown.link(4, column), expected, "column {column}");
        }
        assert_eq!(shown.link(60, 3), None, "below the last line");
    }
}
