//! The rule that finds the input line of Claude Code on its screen, and says what stands in it.

use std::ops::RangeInclusive;

use crate::terminal::Screen;

/// How far up from the cursor the first row of the line can be. Blank rows could belong to the
/// text, so without a limit the rule would read all lines above the screen.
const MOST_ROWS: i32 = 400;

/// What stands in the input line of Claude Code.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct InputLine {
    /// Without the sign `❯`. The `!` of the shell mode belongs to the text, because a message in
    /// that line would run as a command. A hint is no text.
    pub text: String,
    /// The box is too small for the text, so its first rows are missing.
    pub is_cut: bool,
    /// Whether Claude Code's only place for text that is put aside is taken. `None` while a list of
    /// suggestions can cover the words that say so. Then what was seen last counts.
    pub place_is_taken: Option<bool>,
}

/// `None`: something else has the keyboard, or this version draws its input line in another way.
pub(super) fn input_line(screen: &Screen) -> Option<InputLine> {
    // The line in the list of all agents starts a new session.
    if screen.title().rsplit(" · ").next() == Some("claude agents") {
        return None;
    }
    if screen.first_line().starts_with("[Screen Reader Mode: on") {
        Rows(screen).line_for_screen_readers()
    } else {
        Rows(screen).line_in_box()
    }
}

struct Rows<'screen>(&'screen Screen);

impl Rows<'_> {
    fn line_in_box(&self) -> Option<InputLine> {
        let (cursor_row, cursor_column) = self.cursor();
        if cursor_column < 2 {
            return None;
        }
        let (first, is_cut) = self.first_in_box(cursor_row)?;
        let last = self.last_in_box(cursor_row)?;
        if self.shows_subagent(last + 2) {
            return None;
        }
        let mut text = self.text_of(first..=last, 2);
        if self.letter(first, 0) == Some('!') {
            text.insert(0, '!');
        }
        Some(InputLine {
            place_is_taken: self.place_is_taken(first, &text),
            is_cut,
            text,
        })
    }

    /// The row with the sign. If the text is longer than the box, the sign is hidden, and the line
    /// above the box says how many rows are missing (`↑ 3 more`).
    fn first_in_box(&self, cursor_row: i32) -> Option<(i32, bool)> {
        let mut up = (cursor_row - MOST_ROWS..=cursor_row).rev();
        let row = up.find(|&row| !self.is_indented(row))?;
        if matches!(self.letter(row, 0), Some('❯' | '!')) && self.is_blank(row, 1) {
            return self.is_border(row - 1).then_some((row, false));
        }
        let is_cut = row < cursor_row && self.is_border(row) && self.row(row).contains('↑');
        is_cut.then_some((row + 1, true))
    }

    fn last_in_box(&self, cursor_row: i32) -> Option<i32> {
        let below = (cursor_row + 1..self.rows()).find(|&row| !self.is_indented(row))?;
        self.is_border(below).then_some(below - 1)
    }

    /// The list of agents stands below the box. While a subagent is shown, `main` has the empty
    /// mark, and the line writes to the subagent.
    fn shows_subagent(&self, below: i32) -> bool {
        (below..self.rows()).any(|row| {
            let row = self.row(row);
            let agent = row.trim_start_matches(['❯', ' ', '\u{a0}']);
            agent.starts_with("◯ main")
        })
    }

    /// The full-screen view has these words above the box, and a list of suggestions covers that
    /// row from the left. The classic view has them below the box, where any list takes their
    /// place.
    fn place_is_taken(&self, first: i32, text: &str) -> Option<bool> {
        if (0..self.rows()).any(|row| self.row(row).contains("draft stashed")) {
            return Some(true);
        }
        let can_be_covered = if self.0.is_full_screen() {
            (0..5).any(|column| !self.is_blank(first - 2, column))
        } else {
            text.contains(['/', '@'])
        };
        (!can_be_covered).then_some(false)
    }

    /// This mode draws no lines, and the input is the last thing on the screen.
    fn line_for_screen_readers(&self) -> Option<InputLine> {
        let (cursor_row, cursor_column) = self.cursor();
        if cursor_column < 1 {
            return None;
        }
        let has_sign = |row: &i32| self.letter(*row, 0) == Some('$') && self.is_blank(*row, 1);
        let first = (cursor_row - MOST_ROWS..=cursor_row).rev().find(has_sign)?;
        let is_note = |row| {
            let row = self.row(row);
            row.trim().is_empty() || row.starts_with('[')
        };
        let is_last = (cursor_row + 1..self.rows()).all(is_note);
        is_last.then(|| InputLine {
            text: self.text_of(first..=cursor_row, 0),
            is_cut: false,
            // Nobody has measured yet whether the words appear in this mode.
            place_is_taken: Some(true),
        })
    }

    /// The text in these rows, without the sign and without dim letters, which are a hint.
    fn text_of(&self, rows: RangeInclusive<i32>, indent: u16) -> String {
        let (mut text, mut has_hint, mut has_cursor) = (String::new(), false, false);
        let first = *rows.start();
        for row in rows {
            let start = if row == first { 2 } else { indent };
            let mut line = String::new();
            for column in start..self.0.columns() {
                let Some((letter, style)) = self.0.letter(row, column) else {
                    continue;
                };
                if style.dim {
                    has_hint |= letter != ' ';
                    continue;
                }
                has_cursor |= letter != ' ' && (row, column) == self.cursor();
                line.push(letter);
            }
            if row > first {
                text.push('\n');
            }
            text.push_str(line.trim_end());
        }
        // The first letter of a hint stands under the cursor, and there it is not dim.
        if has_hint && has_cursor && text.trim().chars().count() == 1 {
            text.clear();
        }
        text
    }

    fn cursor(&self) -> (i32, u16) {
        let cursor = self.0.cursor();
        (i32::from(cursor.row), cursor.column)
    }

    fn rows(&self) -> i32 {
        i32::from(self.0.rows())
    }

    fn row(&self, row: i32) -> String {
        let letters = (0..self.0.columns()).filter_map(|column| self.letter(row, column));
        letters.collect()
    }

    fn letter(&self, row: i32, column: u16) -> Option<char> {
        self.0.letter(row, column).map(|(letter, _)| letter)
    }

    fn is_blank(&self, row: i32, column: u16) -> bool {
        matches!(self.letter(row, column), Some(' ' | '\u{a0}'))
    }

    /// All rows in the box are, except the first one.
    fn is_indented(&self, row: i32) -> bool {
        self.is_blank(row, 0) && self.is_blank(row, 1)
    }

    /// A line above or below the box. One that is indented belongs to the text.
    fn is_border(&self, row: i32) -> bool {
        !self.is_indented(row) && self.row(row).matches('─').count() >= 10
    }
}

#[cfg(test)]
mod tests;
