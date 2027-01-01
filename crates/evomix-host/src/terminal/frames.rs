//! The rows of the screen as the views know them. Each row has the number of its last change, so
//! that a view which asks gets what is newer than its own number, and nothing else.

use std::time::{SystemTime, UNIX_EPOCH};

use evomix_protocol::terminal::{Cell, Frame, Line, Wants};

use super::Screen;

/// One row as the views know it, with the number of its last change.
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
    /// An empty screen without a program. The numbers begin with the time, or a view that has slept
    /// over a restart of the host could know one that is handed out again.
    pub(super) fn new(columns: u16, rows: u16) -> Self {
        let first = microseconds().max(1);
        let shape = Frame {
            revision: 0,
            columns,
            rows,
            changed: Vec::new(),
            cursor: Some(Cell { column: 0, row: 0 }),
            input: Cell { column: 0, row: 0 },
            above: 0..0,
            wants: Wants::default(),
            text_waits: false,
            ended: true,
        };
        Self {
            revision: first,
            shape_revision: first,
            shape,
            rows: vec![Row::blank(first); usize::from(rows)],
        }
    }

    /// Takes over what is new on the screen. Only a view asks for this, so without a view it costs
    /// nothing. After a crash of the emulator, everything stays as it was.
    pub(super) fn take(&mut self, screen: &mut Screen, text_waits: bool) {
        if screen.has_crashed() {
            return;
        }
        let count = screen.rows();
        let next = self.revision + 1;
        self.rows
            .resize_with(usize::from(count), || Row::blank(next));
        let mut changed = Vec::new();
        for row in screen.take_changed_rows() {
            let Some(slot) = self.rows.get_mut(usize::from(row)) else {
                continue;
            };
            let line = screen.line(i32::from(row));
            if slot.line != line {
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

    /// The program has ended. Its last screen stays, but nothing above it can be read any more, and
    /// nobody takes what people do.
    pub(super) fn end(&mut self, screen: &mut Screen) {
        self.take(screen, false);
        let above = self.shape.above.end;
        let shape = Frame {
            above: above..above,
            wants: Wants::default(),
            text_waits: false,
            ended: true,
            ..self.shape.clone()
        };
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

/// The time since 1970. Numbers that begin with it are higher than all from before, as long as those
/// have not been used up faster than one in a microsecond.
pub(super) fn microseconds() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_micros() as u64
}

#[cfg(test)]
mod tests;
