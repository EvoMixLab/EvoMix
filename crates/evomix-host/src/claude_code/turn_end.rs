//! When a turn is over: the hook says how it ended, the transcript's last row says when.
//!
//! The rows come after the hook, all in one write and about 0.1 to 0.2 s later, so the text of the
//! last answer is mostly not in the transcript yet when the hook arrives. The turn ends when the
//! tailer has taken the last row, after everything before it went out. A `Stop` whose last row
//! does not come is `not_saved`; a `StopFailure` or `Interrupt` waits a short while for its row and
//! is answered without it, which is normal when Claude Code was stopped before anything was shown.

use std::time::{Duration, Instant};

use crate::acp::turn::TurnEndSignal;
use crate::claude_code::messages::Messages;
use crate::claude_code::turn::TurnEnd;
use crate::claude_pty::transcript::RowEnd;

/// How long the last row of a turn may take after `StopFailure` or `Interrupt`.
pub(crate) const LAST_ROW_WAIT: Duration = Duration::from_millis(500);

/// How long after the terminal reports `state=done` a `Stop` turn waits for its last row.
pub(crate) const NOT_SAVED_WAIT: Duration = Duration::from_secs(5);

/// The kind of last row that ends a turn, one for each way a turn ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum EndKind {
    Stop,
    Failure,
    Interrupt,
}

impl EndKind {
    pub(crate) fn of_row(row: RowEnd) -> Self {
        match row {
            RowEnd::Stop => EndKind::Stop,
            RowEnd::Error => EndKind::Failure,
            RowEnd::Interrupt => EndKind::Interrupt,
        }
    }

    fn of_signal(signal: &TurnEndSignal) -> Self {
        match signal {
            TurnEndSignal::Stop { .. } => EndKind::Stop,
            TurnEndSignal::StopFailure { .. } => EndKind::Failure,
            TurnEndSignal::Interrupt { .. } => EndKind::Interrupt,
        }
    }
}

struct HookEnd {
    prompt_id: Option<String>,
    signal: TurnEndSignal,
    kind: EndKind,
}

/// Where the running turn stands for a cancel. A key goes out only while it is `Live`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CancelPhase {
    /// No turn runs, or the last one ended without a stop.
    Idle,
    /// Claude Code has not accepted the turn's message yet.
    Pending,
    /// Claude Code accepted the message and no end hook has come.
    Live,
    /// An `Interrupt` or `StopFailure` hook came: the turn is over and a draft may be in the box.
    Over,
}

/// The text of the running turn and how far its end has come. One lock holds all of it, so that
/// the pieces of a turn go out in the order they were made.
#[derive(Default)]
pub(crate) struct TurnState {
    pub(crate) messages: Messages,
    active: bool,
    /// Claude Code accepted the turn's message: its `UserPromptSubmit` matched what was sent.
    accepted: bool,
    /// A `user` row opened the text: rows after it belong to that turn until it ends or its last
    /// row is read.
    boundary: bool,
    /// The open text is work Claude Code started itself, from before this turn began.
    other_text: bool,
    hook: Option<HookEnd>,
    hook_at: Option<Instant>,
    /// The last row read after the boundary.
    row: Option<EndKind>,
    /// The terminal reported `state=working` since the turn began.
    working: bool,
    done_at: Option<Instant>,
    unreadable: usize,
    ended: bool,
}

impl TurnState {
    /// A new turn starts: the text of the last one is gone, and late rows of it count for nothing
    /// until this turn's `user` row stands before them. Text of work Claude Code started itself
    /// that is still open stays: its rows go on being shown while the message is sent.
    pub(crate) fn begin(&mut self) {
        self.start(true);
    }

    /// A turn begins after other work ended while the message was sent: text open now is the
    /// message's own turn.
    pub(crate) fn begin_after_other_work(&mut self) {
        self.start(false);
    }

    fn start(&mut self, open_is_other: bool) {
        let open = self.boundary.then(|| {
            (
                std::mem::take(&mut self.messages),
                std::mem::take(&mut self.unreadable),
            )
        });
        *self = Self {
            active: true,
            other_text: open_is_other && open.is_some(),
            ..Self::default()
        };
        if let Some((messages, unreadable)) = open {
            self.boundary = true;
            self.messages = messages;
            self.unreadable = unreadable;
        }
    }

    pub(crate) fn abandon(&mut self) {
        self.active = false;
        self.boundary = false;
        self.other_text = false;
    }

    /// Claude Code accepted the turn's message, so a cancel may press keys from now on. Returns
    /// whether an end of a turn had come before the acceptance, which is the end of other work.
    pub(crate) fn mark_accepted(&mut self) -> bool {
        if self.active {
            self.accepted = true;
        }
        self.active && self.ended
    }

    pub(crate) fn cancel_phase(&self) -> CancelPhase {
        // `Stop` alone is not the end: Claude Code can go on after it, and the stop keys still work.
        let stopped = self
            .hook
            .as_ref()
            .is_some_and(|hook| hook.kind != EndKind::Stop);
        if self.active {
            if stopped {
                CancelPhase::Over
            } else if self.ended {
                CancelPhase::Idle
            } else if self.accepted {
                CancelPhase::Live
            } else {
                CancelPhase::Pending
            }
        } else if stopped {
            // A stop by Interrupt or StopFailure can put the message back into the box, so a
            // cancel that comes after the turn ended still has a draft to clear.
            CancelPhase::Over
        } else {
            CancelPhase::Idle
        }
    }

    /// Ends the turn and says how many lines of its transcript could not be read.
    pub(crate) fn finish(&mut self) -> usize {
        self.active = false;
        if !self.ended {
            self.boundary = false;
            self.other_text = false;
        }
        self.unreadable
    }

    /// The `user` row of a turn was read; whether it opened the text. Rows after it belong to
    /// that turn, whether it is EvoMix's prompt or a turn Claude Code started itself.
    pub(crate) fn open_text(&mut self) -> bool {
        if self.boundary {
            return false;
        }
        self.boundary = true;
        true
    }

    /// Whether rows now belong to an open text: the `user` row of the turn stands before them.
    pub(crate) fn text_open(&self) -> bool {
        self.boundary
    }

    /// The `user` row of this turn's message was read: the open text is the turn's own now.
    pub(crate) fn claim_text(&mut self) {
        self.other_text = false;
    }

    /// How many lines of the turn's transcript could not be read.
    pub(crate) fn unreadable_lines(&self) -> usize {
        self.unreadable
    }

    /// Returns whether the line opened the turn's text: the unreadable line can be the turn's
    /// `user` row, and the turn goes on without it.
    pub(crate) fn unreadable_line(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.unreadable += 1;
        if self.boundary || self.ended {
            return false;
        }
        self.boundary = true;
        true
    }

    /// An end hook arrived. The turn ends now only if its last row was read already.
    pub(crate) fn hook_end(
        &mut self,
        prompt_id: Option<String>,
        signal: TurnEndSignal,
        now: Instant,
    ) -> Option<TurnEnd> {
        if !self.active || self.ended {
            return None;
        }
        let kind = EndKind::of_signal(&signal);
        if self.row == Some(kind) {
            self.ended = true;
            self.boundary = false;
            self.other_text = false;
            return Some(TurnEnd::Signal { prompt_id, signal });
        }
        self.hook = Some(HookEnd {
            prompt_id,
            signal,
            kind,
        });
        self.hook_at = Some(now);
        None
    }

    /// A row that can end a turn was read after the boundary: the first such row is the last row.
    /// Without a running turn it ends the open text of a turn Claude Code started itself.
    pub(crate) fn last_row(&mut self, kind: EndKind) -> Option<TurnEnd> {
        if !self.active {
            self.boundary = false;
            self.other_text = false;
            return None;
        }
        if !self.boundary || self.ended || self.row.is_some() {
            return None;
        }
        if self.other_text && self.hook.as_ref().is_none_or(|hook| hook.kind != kind) {
            // The end hook of the other work came before this turn began: its last row closes its
            // text and ends no turn.
            self.boundary = false;
            self.other_text = false;
            self.hook = None;
            self.hook_at = None;
            return None;
        }
        self.row = Some(kind);
        let hook = self.hook.as_ref()?;
        if hook.kind != kind {
            return None;
        }
        let end = TurnEnd::Signal {
            prompt_id: hook.prompt_id.clone(),
            signal: hook.signal.clone(),
        };
        self.ended = true;
        self.boundary = false;
        self.other_text = false;
        Some(end)
    }

    /// The terminal reported `state=working`: a `state=done` from now on belongs to this turn.
    pub(crate) fn state_working(&mut self) {
        if self.active && !self.ended {
            self.working = true;
        }
    }

    /// The terminal reported `state=done`: a `Stop` turn whose last row is missing counts five
    /// seconds from here before it is `not_saved`. The report can be read before the hook
    /// consumer has taken the `Stop` event, so it is kept until the hook says what ended. A turn
    /// that saw no `state=working` ignores the report: the `state=done` of the turn before can
    /// arrive after the next turn began.
    pub(crate) fn state_done(&mut self, now: Instant) {
        if self.active
            && !self.ended
            && self.row.is_none()
            && self.done_at.is_none()
            && self.working
        {
            self.done_at = Some(now);
        }
    }

    /// When the turn ends without its last row, if a limit runs.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        if !self.active || self.ended {
            return None;
        }
        let hook = self.hook.as_ref()?;
        if self.row == Some(hook.kind) {
            return None;
        }
        match hook.kind {
            EndKind::Stop => self.done_at.map(|at| at + NOT_SAVED_WAIT),
            EndKind::Failure | EndKind::Interrupt => self.hook_at.map(|at| at + LAST_ROW_WAIT),
        }
    }

    /// The limit ran: a `Stop` turn becomes `not_saved`, the others end without their last row.
    pub(crate) fn expire(&mut self, now: Instant) -> Option<TurnEnd> {
        let deadline = self.deadline()?;
        if now < deadline {
            return None;
        }
        let hook = self.hook.as_ref()?;
        self.ended = true;
        self.boundary = false;
        self.other_text = false;
        Some(match hook.kind {
            EndKind::Stop => TurnEnd::NotSaved {
                prompt_id: hook.prompt_id.clone(),
            },
            EndKind::Failure | EndKind::Interrupt => TurnEnd::Signal {
                prompt_id: hook.prompt_id.clone(),
                signal: hook.signal.clone(),
            },
        })
    }
}

#[cfg(test)]
mod tests;
