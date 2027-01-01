//! The lines of a difference as they are shown inline: their numbers, their breaks and their marks.

#[cfg(test)]
mod tests;
mod wrap;

use nsh_core::prelude::*;

use crate::exact::{Exact, Piece, Role};

/// A line is cut after this many characters. The cut row says how many are missing.
const CUT_AFTER: usize = 2_000;

/// What one row of a difference is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum DifferenceRowKind {
    Added,
    Removed,
    Unchanged,
    /// Unchanged lines between two hunks, which the patch does not show. `count` is how many.
    Gap,
    /// Git's note that the line above has no line break at its end.
    NoLineBreak,
    /// The end of a line that is cut after 2,000 characters. `count` is how many are missing.
    Cut,
}

/// One row of a difference: a line, or a part of a line that is broken.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct DifferenceRow {
    pub kind: DifferenceRowKind,
    /// The number of the line before the change, on the first row of the line.
    #[prop(nullable)]
    pub old: Option<f64>,
    /// The number of the line after the change, on the first row of the line.
    #[prop(nullable)]
    pub new: Option<f64>,
    pub pieces: Vec<Piece>,
    /// Whether this row goes on with the line above it.
    pub continued: bool,
    pub count: f64,
}

/// The rows of the difference of one file.
#[module]
pub struct Difference;

#[module]
impl Difference {
    /// The rows of the patch of one file, with each line broken at `width` columns.
    pub fn rows(patch: String, width: f64) -> Vec<DifferenceRow> {
        read(&patch, width as usize)
    }
}

/// Reads the rows of the patch of one file, with each line broken at `columns` columns.
fn read(patch: &str, columns: usize) -> Vec<DifferenceRow> {
    let mut reader = Reader::new(columns);
    for line in patch.lines() {
        reader.line(line);
    }
    reader.rows
}

/// Where the reader is in the patch, and the numbers of the next lines.
struct Reader {
    columns: usize,
    rows: Vec<DifferenceRow>,
    /// Whether the lines that come next belong to the hunk of the last header.
    in_hunk: bool,
    /// Whether a hunk has begun, so that the unchanged lines before a later hunk are a gap.
    seen_hunk: bool,
    /// The number of the next line on the old side and on the new side.
    old: usize,
    new: usize,
    /// How many lines each side of the hunk still has.
    old_left: usize,
    new_left: usize,
}

impl Reader {
    fn new(columns: usize) -> Self {
        Self {
            columns,
            rows: Vec::new(),
            in_hunk: false,
            seen_hunk: false,
            old: 0,
            new: 0,
            old_left: 0,
            new_left: 0,
        }
    }

    fn line(&mut self, line: &str) {
        if let Some(header) = line.strip_prefix("@@ -") {
            self.header(header);
        } else if self.in_hunk {
            self.body(line);
        }
    }

    fn header(&mut self, header: &str) {
        let Some((old, old_count, new, new_count)) = parse_header(header) else {
            self.in_hunk = false;
            return;
        };
        // Git names the line before an empty side, so its first line is the next one.
        let first_old = if old_count == 0 { old + 1 } else { old };
        let first_new = if new_count == 0 { new + 1 } else { new };
        if self.seen_hunk && first_old > self.old {
            self.rows.push(marker(
                DifferenceRowKind::Gap,
                (first_old - self.old) as f64,
            ));
        }
        (self.old, self.new) = (first_old, first_new);
        (self.old_left, self.new_left) = (old_count, new_count);
        (self.in_hunk, self.seen_hunk) = (true, true);
    }

    fn body(&mut self, line: &str) {
        if line.starts_with('\\') {
            self.rows.push(marker(DifferenceRowKind::NoLineBreak, 0.0));
            return;
        }
        let text = line.get(1..).unwrap_or_default();
        let both_left = self.old_left > 0 && self.new_left > 0;
        match line.as_bytes().first() {
            Some(b'+') if self.new_left > 0 => {
                self.push_line(DifferenceRowKind::Added, None, Some(self.new as f64), text);
                self.new += 1;
                self.new_left -= 1;
            }
            Some(b'-') if self.old_left > 0 => {
                self.push_line(
                    DifferenceRowKind::Removed,
                    Some(self.old as f64),
                    None,
                    text,
                );
                self.old += 1;
                self.old_left -= 1;
            }
            Some(b' ') | None if both_left => {
                self.push_line(
                    DifferenceRowKind::Unchanged,
                    Some(self.old as f64),
                    Some(self.new as f64),
                    text,
                );
                self.old += 1;
                self.new += 1;
                self.old_left -= 1;
                self.new_left -= 1;
            }
            _ => self.in_hunk = false,
        }
    }

    fn push_line(
        &mut self,
        kind: DifferenceRowKind,
        old: Option<f64>,
        new: Option<f64>,
        text: &str,
    ) {
        let (kept, missing) = cut(text);
        let pieces = Exact::new(kept, Role::File, true).pieces;
        let lines = wrap::break_rows(pieces, self.columns);
        for (index, pieces) in lines.into_iter().enumerate() {
            let first = index == 0;
            self.rows.push(DifferenceRow {
                kind,
                old: if first { old } else { None },
                new: if first { new } else { None },
                pieces,
                continued: !first,
                count: 0.0,
            });
        }
        if missing > 0 {
            self.rows.push(DifferenceRow {
                kind: DifferenceRowKind::Cut,
                old: None,
                new: None,
                pieces: Vec::new(),
                continued: true,
                count: missing as f64,
            });
        }
    }
}

/// A row that stands for a note or a gap, and has no text.
fn marker(kind: DifferenceRowKind, count: f64) -> DifferenceRow {
    DifferenceRow {
        kind,
        old: None,
        new: None,
        pieces: Vec::new(),
        continued: false,
        count,
    }
}

/// The first `CUT_AFTER` characters of a line, and how many characters come after them.
fn cut(text: &str) -> (&str, usize) {
    match text.char_indices().nth(CUT_AFTER) {
        Some((at, _)) => (&text[..at], text[at..].chars().count()),
        None => (text, 0),
    }
}

/// The starts and counts of a hunk header, given without its leading `@@ -`, such as `3,2 +3,2 @@`.
fn parse_header(header: &str) -> Option<(usize, usize, usize, usize)> {
    let (old, rest) = header.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let (old_start, old_count) = range(old)?;
    let (new_start, new_count) = range(new)?;
    Some((old_start, old_count, new_start, new_count))
}

/// A start and a count such as `3,2`. The count is 1 when it is left out.
fn range(text: &str) -> Option<(usize, usize)> {
    match text.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}
