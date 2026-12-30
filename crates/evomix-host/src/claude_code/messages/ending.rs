//! How a turn ends: what still pairs with what, what is taken back, and what is sent from the
//! transcript.

use super::{AnswerState, Messages, Outgoing, Shown, ShownState, chunk, matches, withdrawn};

impl Messages {
    /// The turn ended: `normal` for its normal end, false after an error or a stop. A turn with an
    /// unreadable line takes no message back, because the missing line can be its answer.
    pub(crate) fn turn_end(&mut self, normal: bool, unreadable: bool) -> Vec<Outgoing> {
        let mut out = Vec::new();
        let mut cursor = 0;
        for index in 0..self.shown.len() {
            if self.shown[index].state != ShownState::Open {
                continue;
            }
            let found = (cursor..self.answers.len()).find(|&answer| {
                matches!(self.answers[answer].state, AnswerState::Free { .. })
                    && self.ends_with(&self.shown[index], &self.answers[answer].written(), normal)
            });
            if let Some(answer) = found {
                self.shown[index].state = ShownState::Matched { answer };
                self.answers[answer].state = AnswerState::Matched;
                cursor = answer + 1;
            }
        }
        if normal && !unreadable {
            for index in 0..self.shown.len() {
                if self.shown[index].state == ShownState::Open {
                    self.shown[index].state = ShownState::Withdrawn;
                    out.push(withdrawn(&self.shown[index].id));
                }
            }
        }
        for index in 0..self.answers.len() {
            if matches!(self.answers[index].state, AnswerState::Free { .. }) {
                self.answers[index].state = AnswerState::Emitted;
                out.push(chunk(&self.answers[index].id, &self.answers[index].text()));
            }
        }
        self.settle_matched(unreadable, &mut out);
        out
    }

    /// Sends what a matched message still misses from its answer, and takes the message back
    /// when the display went another way than the transcript. A turn with an unreadable line
    /// takes no message back: the missing line can be its answer.
    fn settle_matched(&mut self, unreadable: bool, out: &mut Vec<Outgoing>) {
        for index in 0..self.shown.len() {
            let ShownState::Matched { answer } = self.shown[index].state else {
                continue;
            };
            let shown = &self.shown[index].text;
            let written = self.answers[answer].written();
            if written.starts_with(shown.as_str()) {
                let rest = self.answers[answer].rest_after(shown.len());
                if !rest.is_empty() {
                    out.push(chunk(&self.shown[index].id, &rest));
                    // The rest is sent from the transcript: batches that come later are ignored.
                    self.shown[index].state = ShownState::Ignored;
                }
            } else if !shown.starts_with(written.as_str()) {
                // The display went another way than the transcript, and the transcript counts.
                self.answers[answer].state = AnswerState::Emitted;
                if unreadable {
                    // The display stays, and the answer is out: a later end sends nothing again.
                    self.shown[index].state = ShownState::Ignored;
                } else {
                    out.push(withdrawn(&self.shown[index].id));
                    self.shown[index].state = ShownState::Withdrawn;
                }
                out.push(chunk(
                    &self.answers[answer].id,
                    &self.answers[answer].text(),
                ));
            }
        }
    }

    /// Whether the answer can belong to the message when the turn ends: after an error the
    /// transcript has only the complete blocks, so a shown message may begin with its answer.
    fn ends_with(&self, shown: &Shown, answer: &str, normal: bool) -> bool {
        matches(shown, answer) || (!normal && shown.complete && shown.text.starts_with(answer))
    }
}
