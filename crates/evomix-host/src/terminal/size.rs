//! The size of a terminal. Each new one makes the program draw its whole screen again, so of the
//! many sizes of a window whose edge is dragged only the first and the last one count.

use std::time::Duration;

use tokio::time::Instant;

/// How long a size has to stay the same if the one before it is less old than this.
const STEADY: Duration = Duration::from_millis(100);

/// The columns and rows that somebody has asked for last, and when they count.
pub(super) struct Size {
    asked: (u16, u16),
    asked_at: Option<Instant>,
    counts_at: Option<Instant>,
}

impl Size {
    pub(super) fn new(columns: u16, rows: u16) -> Self {
        Self {
            asked: within_limits(columns, rows),
            asked_at: None,
            counts_at: None,
        }
    }

    pub(super) fn last(&self) -> (u16, u16) {
        self.asked
    }

    pub(super) fn ask(&mut self, columns: u16, rows: u16, now: Instant) {
        let asked = within_limits(columns, rows);
        if asked == self.asked {
            return;
        }
        let is_dragged = self.asked_at.is_some_and(|at| now < at + STEADY);
        self.counts_at = Some(if is_dragged { now + STEADY } else { now });
        self.asked_at = Some(now);
        self.asked = asked;
    }

    /// When `take` has a new size. `None` if nobody has asked for another one.
    pub(super) fn counts_at(&self) -> Option<Instant> {
        self.counts_at
    }

    /// The new size, as soon as it counts, and only once.
    pub(super) fn take(&mut self, now: Instant) -> Option<(u16, u16)> {
        self.counts_at.take_if(|at| *at <= now)?;
        Some(self.asked)
    }
}

/// At least 20 by 5, which the emulator needs as well, and at most 1,000 by 500.
fn within_limits(columns: u16, rows: u16) -> (u16, u16) {
    (columns.clamp(20, 1000), rows.clamp(5, 500))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_size_counts_at_once_and_many_count_at_their_end() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let mut size = Size::new(200, 50);
        assert_eq!(size.take(at(0)), None, "nobody has asked yet");

        size.ask(120, 40, at(0));
        assert_eq!(size.take(at(0)), Some((120, 40)), "the first one");
        assert_eq!(size.take(at(200)), None, "each counts once");

        let mut size = Size::new(200, 50);
        size.ask(120, 40, at(0));
        assert_eq!(size.take(at(0)), Some((120, 40)));
        size.ask(119, 40, at(30));
        assert_eq!(size.take(at(59)), None);
        size.ask(118, 40, at(60));
        assert_eq!(size.counts_at(), Some(at(160)));
        assert_eq!(size.take(at(159)), None, "another one may follow");
        assert_eq!(size.take(at(160)), Some((118, 40)), "the last one");

        size.ask(100, 40, at(300));
        assert_eq!(size.take(at(300)), Some((100, 40)), "a single one again");
    }

    #[test]
    fn the_same_size_again_changes_nothing() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let mut size = Size::new(200, 50);
        size.ask(200, 50, at(0));
        assert_eq!(size.counts_at(), None, "the size that it has");

        size.ask(120, 40, at(0));
        size.ask(119, 40, at(50));
        size.ask(119, 40, at(140));
        assert_eq!(size.take(at(150)), Some((119, 40)), "it has not changed");
        size.ask(119, 40, at(190));
        size.ask(118, 40, at(200));
        assert_eq!(size.take(at(200)), Some((118, 40)), "nobody drags an edge");
    }

    #[test]
    fn the_last_size_is_the_one_for_the_next_program() {
        let now = Instant::now();
        let mut size = Size::new(200, 50);
        assert_eq!(size.last(), (200, 50));
        size.ask(120, 40, now);
        size.ask(110, 40, now);
        assert_eq!(size.last(), (110, 40), "also while it does not count yet");
    }

    #[test]
    fn sizes_have_limits() {
        assert_eq!(Size::new(3, 1).last(), (20, 5));
        let mut size = Size::new(200, 50);
        size.ask(3, 1, Instant::now());
        assert_eq!(size.last(), (20, 5));
        size.ask(u16::MAX, u16::MAX, Instant::now());
        assert_eq!(size.last(), (1000, 500));
    }
}
