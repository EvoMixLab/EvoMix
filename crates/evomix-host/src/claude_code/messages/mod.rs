//! The text of a turn: the messages Claude Code showed with `MessageDisplay`, the answers of the
//! model in the transcript, and how the two pair.

use std::time::{Duration, Instant};

mod ending;
mod outgoing;

pub(crate) use outgoing::Outgoing;
use outgoing::{chunk, withdrawn};

/// How long an answer without a message waits for one before it is sent from the transcript.
pub(crate) const ANSWER_WAIT: Duration = Duration::from_secs(1);

/// One message as `MessageDisplay` showed it, by its message id.
struct Shown {
    id: String,
    text: String,
    complete: bool,
    state: ShownState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShownState {
    /// Waiting for batches or for its answer.
    Open,
    Matched {
        answer: usize,
    },
    Withdrawn,
    /// Batches of an answer that was already sent from the transcript.
    Ignored,
}

/// One answer of the model: all rows with the same `message.id`, their blocks joined.
struct Answer {
    id: String,
    /// The pieces in block order: what the model wrote, and the type of every other block in
    /// brackets.
    pieces: Vec<Piece>,
    state: AnswerState,
}

/// One piece of an answer: a text block, or the bracketed type of another block, which the model
/// did not write.
struct Piece {
    written: bool,
    text: String,
}

impl Answer {
    /// What the model wrote: the text blocks, which the comparison with the shown messages uses.
    fn written(&self) -> String {
        self.pieces
            .iter()
            .filter(|piece| piece.written)
            .map(|piece| piece.text.as_str())
            .collect()
    }

    /// What is shown: every piece in order, also the bracketed types.
    fn text(&self) -> String {
        self.pieces
            .iter()
            .map(|piece| piece.text.as_str())
            .collect()
    }

    /// What of the shown text comes after the first `shown` bytes of what the model wrote.
    fn rest_after(&self, shown: usize) -> String {
        let mut skip = shown;
        let mut rest = String::new();
        for piece in &self.pieces {
            if piece.written && skip >= piece.text.len() {
                skip -= piece.text.len();
            } else if piece.written && skip > 0 {
                rest.push_str(&piece.text[skip..]);
                skip = 0;
            } else {
                rest.push_str(&piece.text);
            }
        }
        rest
    }
}

enum AnswerState {
    /// No message has taken it yet; it waits [`ANSWER_WAIT`] from `since` to go out alone.
    Free {
        since: Instant,
    },
    Matched,
    Emitted,
}

/// The messages and answers of one turn, in the order they came.
#[derive(Default)]
pub(crate) struct Messages {
    shown: Vec<Shown>,
    answers: Vec<Answer>,
}

impl Messages {
    /// A piece of a shown message, in batch order.
    pub(crate) fn shown(&mut self, message_id: &str, text: &str) -> Vec<Outgoing> {
        if let Some(index) = self.shown_index(message_id) {
            let message = &mut self.shown[index];
            return match message.state {
                ShownState::Open | ShownState::Matched { .. } => {
                    message.text.push_str(text);
                    vec![chunk(message_id, text)]
                }
                ShownState::Withdrawn | ShownState::Ignored => Vec::new(),
            };
        }
        if self.answers.iter().any(|answer| {
            matches!(answer.state, AnswerState::Emitted) && answer.written().starts_with(text)
        }) {
            self.push_shown(message_id, "", ShownState::Ignored);
            return Vec::new();
        }
        // A new message: answers that cannot belong to it go out before its text.
        let mut out = Vec::new();
        match self.first_free(|answer| answer.written().starts_with(text)) {
            Some(index) => {
                self.emit_free_before(index, &mut out);
                self.push_shown(message_id, text, ShownState::Matched { answer: index });
                let message = self.shown.len() - 1;
                self.answers[index].state = AnswerState::Matched;
                self.withdraw_before(message, &mut out);
            }
            None => {
                self.emit_all_free(&mut out);
                self.push_shown(message_id, text, ShownState::Open);
            }
        }
        out.push(chunk(message_id, text));
        out
    }

    /// The final batch of a message arrived with every batch before it.
    pub(crate) fn finished(&mut self, message_id: &str, now: Instant) -> Vec<Outgoing> {
        let Some(index) = self.shown_index(message_id) else {
            return Vec::new();
        };
        let message = &mut self.shown[index];
        if message.state == ShownState::Withdrawn || message.state == ShownState::Ignored {
            return Vec::new();
        }
        message.complete = true;
        let ShownState::Matched { answer } = message.state else {
            return Vec::new();
        };
        if self.answers[answer].written() == message.text {
            return Vec::new();
        }
        // The display and the transcript disagree, so the message waits again and the answer is free.
        self.answers[answer].state = AnswerState::Free { since: now };
        self.shown[index].state = ShownState::Open;
        Vec::new()
    }

    /// A text block of an assistant row in the transcript; rows with the same `message.id` are
    /// one answer.
    pub(crate) fn answer_text(
        &mut self,
        message_id: &str,
        text: &str,
        now: Instant,
    ) -> Vec<Outgoing> {
        self.answer_piece(message_id, text, true, now)
    }

    /// A block of another type in an assistant row: its type in brackets is shown, and the
    /// comparison with the shown messages leaves it out, because the model did not write it.
    pub(crate) fn answer_other(
        &mut self,
        message_id: &str,
        text: &str,
        now: Instant,
    ) -> Vec<Outgoing> {
        self.answer_piece(message_id, text, false, now)
    }

    fn answer_piece(
        &mut self,
        message_id: &str,
        text: &str,
        written: bool,
        now: Instant,
    ) -> Vec<Outgoing> {
        if text.is_empty() {
            return Vec::new();
        }
        let piece = Piece {
            written,
            text: text.to_owned(),
        };
        let mut out = Vec::new();
        if let Some(index) = self.answers.iter().position(|a| a.id == message_id) {
            self.answers[index].pieces.push(piece);
            match self.answers[index].state {
                AnswerState::Emitted => out.push(chunk(message_id, text)),
                AnswerState::Free { .. } => self.match_answer(index, &mut out),
                AnswerState::Matched => {}
            }
            return out;
        }
        self.answers.push(Answer {
            id: message_id.to_owned(),
            pieces: vec![piece],
            state: AnswerState::Free { since: now },
        });
        let index = self.answers.len() - 1;
        self.match_answer(index, &mut out);
        out
    }

    /// Answers that have waited [`ANSWER_WAIT`] without a message go out from the transcript;
    /// free answers that came before a due one go out first, so the order stays the answers' own.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<Outgoing> {
        let mut out = Vec::new();
        for index in 0..self.answers.len() {
            let due = matches!(
                self.answers[index].state,
                AnswerState::Free { since } if since + ANSWER_WAIT <= now
            );
            if due {
                self.emit_free_before(index, &mut out);
                self.emit(index, &mut out);
            }
        }
        out
    }

    /// When the next answer without a message falls due.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.answers
            .iter()
            .filter_map(|answer| match answer.state {
                AnswerState::Free { since } => Some(since + ANSWER_WAIT),
                _ => None,
            })
            .min()
    }

    fn push_shown(&mut self, id: &str, text: &str, state: ShownState) {
        self.shown.push(Shown {
            id: id.to_owned(),
            text: text.to_owned(),
            complete: false,
            state,
        });
    }

    fn shown_index(&self, message_id: &str) -> Option<usize> {
        self.shown
            .iter()
            .position(|message| message.id == message_id)
    }

    fn first_free(&self, mut matches: impl FnMut(&Answer) -> bool) -> Option<usize> {
        self.answers
            .iter()
            .position(|answer| matches!(answer.state, AnswerState::Free { .. }) && matches(answer))
    }

    /// Pairs a free answer with the first shown message that is still open and matches it.
    fn match_answer(&mut self, index: usize, out: &mut Vec<Outgoing>) {
        let text = self.answers[index].written();
        let Some(message) = (0..self.shown.len()).find(|&message| {
            self.shown[message].state == ShownState::Open && matches(&self.shown[message], &text)
        }) else {
            return;
        };
        self.emit_free_before(index, out);
        self.shown[message].state = ShownState::Matched { answer: index };
        self.answers[index].state = AnswerState::Matched;
        self.withdraw_before(message, out);
    }

    fn emit_free_before(&mut self, before: usize, out: &mut Vec<Outgoing>) {
        for index in 0..before.min(self.answers.len()) {
            if matches!(self.answers[index].state, AnswerState::Free { .. }) {
                self.emit(index, out);
            }
        }
    }

    fn emit(&mut self, index: usize, out: &mut Vec<Outgoing>) {
        if matches!(self.answers[index].state, AnswerState::Free { .. }) {
            self.answers[index].state = AnswerState::Emitted;
            out.push(chunk(&self.answers[index].id, &self.answers[index].text()));
        }
    }

    fn emit_all_free(&mut self, out: &mut Vec<Outgoing>) {
        self.emit_free_before(self.answers.len(), out);
    }

    /// A later message was matched, so complete messages before it have no answer.
    fn withdraw_before(&mut self, before: usize, out: &mut Vec<Outgoing>) {
        for index in 0..before.min(self.shown.len()) {
            if self.shown[index].state == ShownState::Open && self.shown[index].complete {
                self.shown[index].state = ShownState::Withdrawn;
                out.push(withdrawn(&self.shown[index].id));
            }
        }
    }
}

/// Whether `answer` can be the answer of `shown`: the same text when the message is complete, and
/// the same beginning while its batches are still missing.
fn matches(shown: &Shown, answer: &str) -> bool {
    if shown.complete {
        answer == shown.text
    } else {
        answer.starts_with(&shown.text)
    }
}

#[cfg(test)]
mod tests;
