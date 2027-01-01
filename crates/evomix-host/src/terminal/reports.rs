//! What a program has reported about its state (OSC 7501).

use tokio::time::Instant;

use super::screen::Said;

/// What the program has reported so far. Every command in the terminal can write such a report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reported {
    /// It has asked whether this terminal understands reports.
    pub was_asked: bool,
    /// It has been idle at least once.
    pub was_idle: bool,
    /// The last report and its time. `None`: the program has reported nothing yet.
    pub last: Option<(ReportedState, Instant)>,
    /// How often it has reported `Working`, and how often `Done`. One read can hold the end of a
    /// turn and the beginning of the next.
    pub working: u64,
    pub done: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportedState {
    Idle,
    Working,
    Done,
    Error,
    Blocked(Option<BlockedBy>),
}

/// What a blocked program waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedBy {
    Permission,
    Question,
    SignIn,
}

impl Reported {
    /// Adds what one read has brought. `false` if that was nothing.
    pub(super) fn add(&mut self, said: &Said) -> bool {
        self.was_asked |= said.was_asked;
        for &state in &said.reports {
            self.was_idle |= state == ReportedState::Idle;
            self.working += u64::from(state == ReportedState::Working);
            self.done += u64::from(state == ReportedState::Done);
            self.last = Some((state, Instant::now()));
        }
        said.was_asked || !said.reports.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_read_adds_to_what_was_there() {
        let mut reported = Reported::default();
        assert!(!reported.add(&Said::default()), "nothing to report");
        let question = Said {
            was_asked: true,
            ..Said::default()
        };
        assert!(reported.add(&question), "somebody may wait for this");
        assert!(reported.was_asked && reported.last.is_none());

        use ReportedState::{Done, Idle, Working};
        for reports in [vec![Idle, Working, Done, Working, Done], vec![Working]] {
            let said = Said {
                reports,
                ..Said::default()
            };
            assert!(reported.add(&said));
        }
        assert!(reported.was_asked && reported.was_idle);
        assert_eq!((reported.working, reported.done), (3, 2));
        assert!(reported.last.is_some_and(|(last, _)| last == Working));
    }
}
