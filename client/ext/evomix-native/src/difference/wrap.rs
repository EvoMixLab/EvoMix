//! Breaks the pieces of one line into rows of screen columns. A mark is never split.

use crate::exact::{Piece, PieceKind};

/// A joiner sticks to the character after it, so that a row never ends with one.
const JOINER: char = '\u{200d}';

/// The rows of one line: its pieces, broken at `columns` screen columns.
pub(super) fn break_rows(pieces: Vec<Piece>, columns: usize) -> Vec<Vec<Piece>> {
    let mut breaker = Breaker {
        columns,
        rows: Vec::new(),
        row: Vec::new(),
        used: 0,
        last: None,
    };
    for piece in pieces {
        match piece.kind {
            PieceKind::Character => breaker.mark(piece),
            _ => breaker.text(&piece.text),
        }
    }
    breaker.finish()
}

/// The rows built so far, and the row that is being filled.
struct Breaker {
    columns: usize,
    rows: Vec<Vec<Piece>>,
    row: Vec<Piece>,
    /// The screen columns that the row being filled uses.
    used: usize,
    /// The last character of a text on that row.
    last: Option<char>,
}

impl Breaker {
    /// Adds text character by character, and breaks it where a character does not fit.
    fn text(&mut self, text: &str) {
        let mut start = 0;
        for (at, character) in text.char_indices() {
            let width = column_width(character);
            if self.breaks_before(width) {
                self.push_text(&text[start..at]);
                self.new_row();
                start = at;
            }
            self.used += width;
            self.last = Some(character);
        }
        self.push_text(&text[start..]);
    }

    /// Adds a mark as one piece, on a new row if it does not fit on this one.
    fn mark(&mut self, piece: Piece) {
        let width = mark_width(&piece.text, piece.count);
        if self.breaks_before(width) {
            self.new_row();
        }
        self.used += width;
        self.last = None;
        self.row.push(piece);
    }

    /// A row with nothing on it takes anything, however wide. A joiner keeps the character after it.
    fn breaks_before(&self, width: usize) -> bool {
        width > 0 && self.used > 0 && self.used + width > self.columns && self.last != Some(JOINER)
    }

    fn push_text(&mut self, text: &str) {
        if !text.is_empty() {
            self.row.push(Piece {
                kind: PieceKind::Text,
                text: text.to_owned(),
                count: 1.0,
            });
        }
    }

    fn new_row(&mut self) {
        self.rows.push(std::mem::take(&mut self.row));
        self.used = 0;
    }

    /// Always at least one row, so that an empty line still has its row.
    fn finish(mut self) -> Vec<Vec<Piece>> {
        self.rows.push(self.row);
        self.rows
    }
}

/// The screen columns that a character takes. Marks, joiners and skin tone modifiers take none,
/// so that they never start a row. A tab takes five columns, with the blank that the client puts
/// behind it. The widths of symbols are approximations.
fn column_width(character: char) -> usize {
    match u32::from(character) {
        0x09 => 5,
        0x0300..=0x036F
        | 0x200D
        | 0xFE00..=0xFE0F
        | 0x20D0..=0x20FF
        | 0xE0020..=0xE007F
        | 0xE0100..=0xE01EF
        | 0x1F3FB..=0x1F3FF => 0,
        0x0020..=0x024F | 0x0370..=0x03FF | 0x0400..=0x04FF | 0x2190..=0x21FF | 0x2500..=0x257F => {
            1
        }
        0x1F000..=0x1FAFF | 0x2600..=0x27BF => 3,
        _ => 2,
    }
}

/// The screen columns of a mark such as "U+202E" in brackets, and of its count when it stands for
/// more than one character.
fn mark_width(name: &str, count: f64) -> usize {
    let count = count as usize;
    let mut width = name.chars().count() + 2;
    if count > 1 {
        let digits = count.to_string().len();
        width += 3 + digits + (digits - 1) / 3;
    }
    width
}
