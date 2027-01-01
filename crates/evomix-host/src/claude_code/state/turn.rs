//! How the running turn moves toward its end: the hook that says how, the last row that says
//! when, the terminal's `state=done`, and the lines of the transcript that cannot be read.

use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::acp::turn::TurnEndSignal;
use crate::claude_code::state::Shared;
use crate::claude_code::turn::TurnEnd;
use crate::claude_code::turn_end::{CancelPhase, EndKind};

impl Shared {
    /// The `user` row of the turn's message was read: rows after it belong to this turn. A row
    /// that is not EvoMix's message and opens the text begins work that Claude Code started itself.
    pub(crate) async fn on_user_row(&self, ours: bool) {
        let mut turn = self.turn.lock().await;
        if ours {
            turn.claim_text();
        }
        let own_begins = !ours && turn.other_work_opens();
        if turn.open_text() {
            self.changed.send_modify(|count| *count += 1);
        }
        if own_begins {
            self.tell_own_work_started(None).await;
        }
    }

    /// A row that can end a turn was read from the transcript.
    pub(crate) async fn on_turn_row(&self, kind: EndKind) {
        let mut turn = self.turn.lock().await;
        let end = turn.last_row(kind);
        let (own, accepted) = (!turn.is_ours(), turn.is_accepted());
        self.changed.send_modify(|count| *count += 1);
        drop(turn);
        if let Some(end) = end {
            self.deliver_end(end, own, accepted).await;
        }
    }

    /// Claude Code sent its end hook; the turn ends at its last row or at a limit.
    pub(crate) async fn on_hook_end(&self, prompt_id: Option<String>, signal: TurnEndSignal) {
        if matches!(signal, TurnEndSignal::Interrupt { .. }) {
            self.interrupts.fetch_add(1, Ordering::SeqCst);
        }
        let mut turn = self.turn.lock().await;
        let end = turn.hook_end(prompt_id, signal, Instant::now());
        let (own, accepted) = (!turn.is_ours(), turn.is_accepted());
        self.changed.send_modify(|count| *count += 1);
        drop(turn);
        if let Some(end) = end {
            self.deliver_end(end, own, accepted).await;
        }
    }

    /// Gives the end of a turn to the prompt that waits for it, or tells the client how the work
    /// that Claude Code started itself ended. The rows after the end of the prompt's own turn
    /// belong to whatever follows, so the turn settles before they are read.
    async fn deliver_end(&self, end: TurnEnd, own: bool, accepted: bool) {
        if own && !self.turns().holds_slot() {
            self.finish_own_work(end).await;
        } else {
            self.turns().end(end);
            if accepted {
                self.turns().wait_free().await;
            }
        }
    }

    /// The terminal reported `state=working`.
    pub(crate) async fn on_state_working(&self) {
        self.turn.lock().await.state_working();
        self.working.send_modify(|count| *count += 1);
    }

    /// How many Interrupt hooks have come in this session.
    pub(crate) fn interrupts(&self) -> u64 {
        self.interrupts.load(Ordering::SeqCst)
    }

    /// Where the running turn stands for a cancel. A prompt that holds its slot but has not
    /// begun its turn yet is Pending, before the state the turn before it left behind.
    pub(crate) async fn cancel_phase(&self) -> CancelPhase {
        let turn = self.turn.lock().await;
        if self.turns().is_starting() {
            return CancelPhase::Pending;
        }
        turn.cancel_phase()
    }

    /// Claude Code accepted the turn's message, so a cancel may press keys from now on. Returns
    /// whether an end of other work had ended the turn before the acceptance.
    pub(crate) async fn message_accepted(&self) -> bool {
        let mut turn = self.turn.lock().await;
        let ended = turn.mark_accepted();
        self.changed.send_modify(|count| *count += 1);
        ended
    }

    /// The terminal reported `state=done`.
    pub(crate) async fn on_state_done(&self) {
        let mut turn = self.turn.lock().await;
        turn.state_done(Instant::now());
        self.changed.send_modify(|count| *count += 1);
    }

    /// When the running turn ends without its last row, if a limit runs.
    pub(crate) async fn turn_deadline(&self) -> Option<Instant> {
        self.turn.lock().await.deadline()
    }

    /// A limit ran: the turn ends without its last row.
    pub(crate) async fn turn_expired(&self, now: Instant) {
        let mut turn = self.turn.lock().await;
        let end = turn.expire(now);
        let (own, accepted) = (!turn.is_ours(), turn.is_accepted());
        if end.is_some() {
            self.changed.send_modify(|count| *count += 1);
        }
        drop(turn);
        if let Some(end) = end {
            self.deliver_end(end, own, accepted).await;
        }
    }

    /// One line of the turn's transcript could not be read; the line can be the turn's `user`
    /// row, which opens the turn's text.
    pub(crate) async fn unreadable_line(&self) {
        let mut turn = self.turn.lock().await;
        if turn.unreadable_line() {
            self.changed.send_modify(|count| *count += 1);
        }
    }

    /// Lines of the transcript could not be read when the session was loaded; the history shows
    /// what could be read.
    pub(crate) fn loaded_unreadable(&self, count: usize) {
        let detail = if count == 1 {
            "1 line of Claude Code's transcript could not be read; the conversation shows what could be read.".to_owned()
        } else {
            format!(
                "{count} lines of Claude Code's transcript could not be read; the conversation shows what could be read."
            )
        };
        self.problem("transcript_unreadable", detail);
    }

    /// The transcript file itself can no longer be read, so no turn can end at its last row.
    pub(crate) async fn transcript_unreadable(&self, reason: &str) {
        let detail = format!(
            "EvoMix can no longer read Claude Code's transcript at {}: {reason}",
            self.transcript_path.display()
        );
        self.fail(
            "transcript_unreadable",
            detail.clone(),
            format!("{detail}. Close the session and open it again."),
        );
    }
}
