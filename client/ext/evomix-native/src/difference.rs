//! The lines of a difference as they are shown inline: their numbers, their breaks and their marks.

#[cfg(test)]
mod tests;
mod wrap;

use nsh_core::prelude::*;

use crate::background::attempt;
use crate::exact::{Exact, Piece, Role};
use crate::problem::{Problem, ProblemCode};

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

/// The rows of one file's difference, or the problem that stopped them from being read.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct DifferenceRows {
    /// The rows, in order. Empty when there is a problem.
    pub rows: Vec<DifferenceRow>,
    /// Why the rows cannot be read, such as a hunk header that cannot be read.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

/// The rows of the difference of one file.
#[module]
pub struct Difference;

#[module]
impl Difference {
    /// The rows of the patch of one file, with each line broken at `width` columns. Works on the background threads.
    pub async fn rows(patch: String, width: f64) -> DifferenceRows {
        match attempt(async move { read(&patch, width as usize) }).await {
            Ok(rows) => DifferenceRows {
                rows,
                problem: None,
            },
            Err(problem) => DifferenceRows {
                rows: Vec::new(),
                problem: Some(problem),
            },
        }
    }
}

/// Reads the rows of the patch of one file, with each line broken at `columns` columns.
fn read(patch: &str, columns: usize) -> Result<Vec<DifferenceRow>, Problem> {
    let mut reader = Reader::default();
    for raw in patch.split_inclusive('\n') {
        reader.line(raw)?;
    }
    reader.end_hunk()?;
    let layout = Layout {
        columns,
        marks_carriage_returns: reader.marks_carriage_returns(),
    };
    let mut rows = Vec::new();
    for item in reader.items {
        match item {
            Item::Note(row) => rows.push(row),
            Item::Line(line) => push_line(&mut rows, &line, layout),
        }
    }
    Ok(rows)
}

/// How the lines of one patch are broken.
#[derive(Clone, Copy)]
struct Layout {
    columns: usize,
    /// Whether every carriage return gets a mark. It is decided once for the whole patch.
    marks_carriage_returns: bool,
}

/// One item of the patch, in order: a note, or a line of the file that is broken later.
enum Item<'a> {
    Note(DifferenceRow),
    Line(FileLine<'a>),
}

/// A line of the file, without its line break.
struct FileLine<'a> {
    kind: DifferenceRowKind,
    old: Option<f64>,
    new: Option<f64>,
    text: &'a str,
    ending: Ending,
}

/// How a line of the patch ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    CrLf,
    Lf,
    /// The patch ends without a line break.
    Missing,
}

/// Where the reader is in the patch, and the numbers of the next lines.
#[derive(Default)]
struct Reader<'a> {
    items: Vec<Item<'a>>,
    /// Whether a hunk has begun. Lines before the first hunk are the header of the file, not rows.
    seen_hunk: bool,
    /// The number of the next line on the old side and on the new side.
    old: usize,
    new: usize,
    /// How many lines each side of the hunk still has.
    old_left: usize,
    new_left: usize,
}

impl<'a> Reader<'a> {
    fn line(&mut self, raw: &'a str) -> Result<(), Problem> {
        let (line, ending) = split_ending(raw);
        if line.starts_with("@@") {
            return self.header(line);
        }
        if self.seen_hunk {
            self.body(line, ending)?;
        }
        Ok(())
    }

    fn header(&mut self, line: &str) -> Result<(), Problem> {
        let Some((old, old_count, new, new_count)) = parse_header(line) else {
            return Err(unreadable_header(line));
        };
        self.end_hunk()?;
        // Git names the line before an empty side, so its first line is the next one.
        let first_old = if old_count == 0 {
            old.saturating_add(1)
        } else {
            old
        };
        let first_new = if new_count == 0 {
            new.saturating_add(1)
        } else {
            new
        };
        if self.seen_hunk && first_old > self.old {
            let count = (first_old - self.old) as f64;
            self.items
                .push(Item::Note(marker(DifferenceRowKind::Gap, count)));
        }
        (self.old, self.new) = (first_old, first_new);
        (self.old_left, self.new_left) = (old_count, new_count);
        self.seen_hunk = true;
        Ok(())
    }

    fn body(&mut self, line: &'a str, ending: Ending) -> Result<(), Problem> {
        if line.starts_with('\\') {
            self.items
                .push(Item::Note(marker(DifferenceRowKind::NoLineBreak, 0.0)));
            return Ok(());
        }
        let text = line.get(1..).unwrap_or_default();
        let both_left = self.old_left > 0 && self.new_left > 0;
        match line.as_bytes().first() {
            Some(b'+') if self.new_left > 0 => {
                self.add(
                    DifferenceRowKind::Added,
                    None,
                    Some(self.new as f64),
                    text,
                    ending,
                );
                self.new += 1;
                self.new_left -= 1;
            }
            Some(b'-') if self.old_left > 0 => {
                self.add(
                    DifferenceRowKind::Removed,
                    Some(self.old as f64),
                    None,
                    text,
                    ending,
                );
                self.old += 1;
                self.old_left -= 1;
            }
            Some(b' ') | None if both_left => {
                let (old, new) = (Some(self.old as f64), Some(self.new as f64));
                self.add(DifferenceRowKind::Unchanged, old, new, text, ending);
                self.old += 1;
                self.new += 1;
                self.old_left -= 1;
                self.new_left -= 1;
            }
            _ => return Err(line_outside_hunk(line)),
        }
        Ok(())
    }

    /// The last hunk must have every line that its header counts, or its lines are not all shown.
    fn end_hunk(&self) -> Result<(), Problem> {
        if self.old_left > 0 || self.new_left > 0 {
            return Err(hunk_ends_early());
        }
        Ok(())
    }

    fn add(
        &mut self,
        kind: DifferenceRowKind,
        old: Option<f64>,
        new: Option<f64>,
        text: &'a str,
        ending: Ending,
    ) {
        let line = FileLine {
            kind,
            old,
            new,
            text,
            ending,
        };
        self.items.push(Item::Line(line));
    }

    /// A carriage return is a mark unless every line break of the content is a CR LF pair. A lone
    /// carriage return makes every one of them a mark.
    fn marks_carriage_returns(&self) -> bool {
        self.items.iter().any(|item| match item {
            Item::Line(line) => line.ending == Ending::Lf || line.text.contains('\r'),
            Item::Note(_) => false,
        })
    }
}

/// Adds the rows of one line. Only the first row has its numbers.
fn push_line(rows: &mut Vec<DifferenceRow>, line: &FileLine<'_>, layout: Layout) {
    let (kept, missing) = cut(line.text);
    // A cut line ends before its line break, so the mark of that break is left out.
    let ends_in_mark = layout.marks_carriage_returns && line.ending == Ending::CrLf && missing == 0;
    let shown = if ends_in_mark {
        format!("{kept}\r")
    } else {
        kept.to_owned()
    };
    let pieces = Exact::new(&shown, Role::File, true).pieces;
    for (index, row_pieces) in wrap::break_rows(pieces, layout.columns)
        .into_iter()
        .enumerate()
    {
        let first = index == 0;
        rows.push(DifferenceRow {
            kind: line.kind,
            old: if first { line.old } else { None },
            new: if first { line.new } else { None },
            pieces: row_pieces,
            continued: !first,
            count: 0.0,
        });
    }
    if missing > 0 {
        rows.push(DifferenceRow {
            kind: DifferenceRowKind::Cut,
            old: None,
            new: None,
            pieces: Vec::new(),
            continued: true,
            count: missing as f64,
        });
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

/// A line without its line break, and how the break was written.
fn split_ending(raw: &str) -> (&str, Ending) {
    if let Some(line) = raw.strip_suffix("\r\n") {
        (line, Ending::CrLf)
    } else if let Some(line) = raw.strip_suffix('\n') {
        (line, Ending::Lf)
    } else {
        (raw, Ending::Missing)
    }
}

/// The error for a hunk header that cannot be read, so that its lines are not dropped silently.
fn unreadable_header(line: &str) -> Problem {
    Problem::new(
        ProblemCode::Difference,
        None,
        Some(format!("The hunk header cannot be read: {}", cut(line).0)),
    )
}

/// The error for a line that does not fit the hunk above it, so that the line is not dropped silently.
fn line_outside_hunk(line: &str) -> Problem {
    Problem::new(
        ProblemCode::Difference,
        None,
        Some(format!(
            "A line does not fit the hunk above it: {}",
            cut(line).0
        )),
    )
}

/// The error for a hunk that ends before the lines that its header counts.
fn hunk_ends_early() -> Problem {
    Problem::new(
        ProblemCode::Difference,
        None,
        Some("A hunk ends before the lines that its header counts.".to_owned()),
    )
}

/// The first `CUT_AFTER` characters of a line, and how many characters come after them.
fn cut(text: &str) -> (&str, usize) {
    match text.char_indices().nth(CUT_AFTER) {
        Some((at, _)) => (&text[..at], text[at..].chars().count()),
        None => (text, 0),
    }
}

/// The starts and counts of a hunk header such as `@@ -3,2 +3,2 @@`.
fn parse_header(line: &str) -> Option<(usize, usize, usize, usize)> {
    let header = line.strip_prefix("@@ -")?;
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
