//! One answer of the model: the blocks of its transcript rows, and what of it was shown.

use std::time::Instant;

/// One answer of the model: all rows with the same `message.id`, their blocks joined.
pub(super) struct Answer {
    pub(super) id: String,
    /// The pieces in block order: what the model wrote, and the type of every other block in
    /// brackets.
    pub(super) pieces: Vec<Piece>,
    pub(super) state: AnswerState,
}

/// One piece of an answer: a text block, or the bracketed type of another block, which the model
/// did not write.
pub(super) struct Piece {
    pub(super) written: bool,
    pub(super) text: String,
}

impl Answer {
    /// What the model wrote: the text blocks, which the comparison with the shown messages uses.
    pub(super) fn written(&self) -> String {
        self.pieces
            .iter()
            .filter(|piece| piece.written)
            .map(|piece| piece.text.as_str())
            .collect()
    }

    /// What is shown: every piece in order, also the bracketed types.
    pub(super) fn text(&self) -> String {
        self.pieces
            .iter()
            .map(|piece| piece.text.as_str())
            .collect()
    }

    /// What of the shown text comes after the first `shown` bytes of what the model wrote.
    pub(super) fn rest_after(&self, shown: usize) -> String {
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

pub(super) enum AnswerState {
    /// No message has taken it yet; it waits [`ANSWER_WAIT`] from `since` to go out alone.
    Free {
        since: Instant,
    },
    Matched,
    Emitted,
}
