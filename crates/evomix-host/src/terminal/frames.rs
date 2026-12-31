//! The rows of the screen as the views know them. Each row has the number of its last change, so
//! that a view which asks gets what is newer than its own number, and nothing else.

use evomix_protocol::terminal::{Cell, Frame, Line, Wants};

use super::Screen;

/// One row as the views know it, with the number of its last change. A row that a larger screen
/// has just added has number 0 until `take` gives it one.
#[derive(Clone)]
struct Row {
    number: u64,
    line: Line,
}

impl Row {
    fn blank(number: u64) -> Self {
        Self {
            number,
            line: Line { runs: Vec::new() },
        }
    }
}

/// The rows as the views know them. `shape` holds all the rest of a frame, under one number.
pub(super) struct Frames {
    /// The last number that was handed out. A change takes the next one.
    revision: u64,
    /// The number of the last change of `shape`.
    shape_revision: u64,
    /// The size, cursor, input, lines above, wants, `text_waits` and `ended`. Its `changed` stays
    /// empty.
    shape: Frame,
    rows: Vec<Row>,
}

impl Frames {
    /// An empty screen without a program.
    pub(super) fn new(columns: u16, rows: u16) -> Self {
        let shape = Frame {
            revision: 0,
            columns,
            rows,
            changed: Vec::new(),
            cursor: Some(Cell { column: 0, row: 0 }),
            input: Cell { column: 0, row: 0 },
            above: 0..0,
            wants: Wants {
                mouse: false,
                full_screen: false,
                marked_paste: false,
                application_arrows: false,
            },
            text_waits: false,
            ended: true,
        };
        Self {
            revision: 1,
            shape_revision: 1,
            shape,
            rows: vec![Row::blank(1); usize::from(rows)],
        }
    }

    /// Takes over what is new on the screen. Only a view asks for this, so without a view it costs
    /// nothing.
    pub(super) fn take(&mut self, screen: &mut Screen, text_waits: bool) {
        let count = screen.rows();
        self.rows.resize_with(usize::from(count), || Row::blank(0));
        let mut changed = Vec::new();
        for row in screen.take_changed_rows() {
            let Some(slot) = self.rows.get_mut(usize::from(row)) else {
                continue;
            };
            let line = screen.line(i32::from(row));
            // A row that a larger screen has just added counts as new, even when it is empty.
            if row >= self.shape.rows || slot.line != line {
                slot.line = line;
                changed.push(usize::from(row));
            }
        }
        let shape = Frame {
            revision: 0,
            columns: screen.columns(),
            rows: count,
            changed: Vec::new(),
            cursor: screen.cursor_is_shown().then(|| screen.cursor()),
            input: screen.cursor(),
            above: screen.above(),
            wants: screen.wants(),
            text_waits,
            ended: false,
        };
        self.publish(shape, changed);
    }

    /// The program has ended. The rows stay, and nothing above them can be read any more.
    pub(super) fn end(&mut self) {
        let mut shape = self.shape.clone();
        shape.ended = true;
        shape.above = shape.above.end..shape.above.end;
        self.publish(shape, Vec::new());
    }

    /// What is newer than `revision`, or `None`. With 0, and with a number that never was, the
    /// whole screen.
    pub(super) fn after(&self, revision: u64) -> Option<Frame> {
        let since = if revision > self.revision {
            0
        } else {
            revision
        };
        let changed: Vec<(u16, Line)> = (0..self.shape.rows)
            .zip(&self.rows)
            .filter(|(_, row)| row.number > since)
            .map(|(index, row)| (index, row.line.clone()))
            .collect();
        if changed.is_empty() && self.shape_revision <= since {
            return None;
        }
        Some(Frame {
            revision: self.revision,
            changed,
            ..self.shape.clone()
        })
    }

    /// Gives the changes and a changed shape one new number, and keeps the shape.
    fn publish(&mut self, shape: Frame, changed: Vec<usize>) {
        let shape_changed = shape != self.shape;
        if changed.is_empty() && !shape_changed {
            return;
        }
        self.revision += 1;
        for index in changed {
            if let Some(row) = self.rows.get_mut(index) {
                row.number = self.revision;
            }
        }
        if shape_changed {
            self.shape = shape;
            self.shape_revision = self.revision;
        }
    }
}

#[cfg(test)]
mod tests;
