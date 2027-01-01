//! What waits to be written to a program: one piece after the other, and each of them whole.

use std::collections::VecDeque;

use super::InputError;

/// How many bytes of answers wait for a program that asks and does not read.
const ANSWERS: usize = 4 << 10;
/// How many bytes wait of what a person has typed and pasted.
pub(super) const TYPED: usize = 1 << 20;
const ESC: u8 = 0x1b;

/// Both counts also have the piece that is being written.
#[derive(Default)]
pub(super) struct Queue {
    answers: Vec<u8>,
    answers_waiting: usize,
    typed: VecDeque<Vec<u8>>,
    typed_waiting: usize,
    /// The last piece had answers.
    has_answered: bool,
    /// How many pieces without answers were added so far. That is also the number of the last one.
    added: u64,
    /// How many of them are written.
    written: u64,
}

#[derive(PartialEq, Eq)]
pub(super) enum Piece {
    Answers(Vec<u8>),
    Typed(Vec<u8>),
}

impl Piece {
    pub(super) fn bytes(&self) -> &[u8] {
        match self {
            Self::Answers(bytes) | Self::Typed(bytes) => bytes,
        }
    }
}

impl Queue {
    /// Adds answers to the questions of the program. Those for which there is no room are left out.
    pub(super) fn add_answers(&mut self, answers: &[u8]) {
        let fitting = whole_answers(answers, ANSWERS - self.answers_waiting);
        self.answers.extend_from_slice(fitting);
        self.answers_waiting += fitting.len();
    }

    /// Whether there is room for this many bytes that a person has typed or pasted.
    pub(super) fn has_room(&self, count: usize) -> Result<(), InputError> {
        let fits = self.typed_waiting + count <= TYPED;
        fits.then_some(()).ok_or(InputError::Full)
    }

    /// Adds what a person has typed or pasted: all of it, or nothing if there is no room.
    pub(super) fn add_typed(&mut self, bytes: Vec<u8>) -> Result<(), InputError> {
        self.has_room(bytes.len())?;
        self.add(bytes);
        Ok(())
    }

    /// Adds what the host itself writes, for which there is always room.
    pub(super) fn add(&mut self, bytes: Vec<u8>) {
        self.typed_waiting += bytes.len();
        self.typed.push_back(bytes);
        self.added += 1;
    }

    /// The number of the last piece that was added.
    pub(super) fn added(&self) -> u64 {
        self.added
    }

    /// The next piece to write. Answers go first. But no two pieces of them while a key waits, or
    /// nobody could stop a program that asks without a pause.
    pub(super) fn next(&mut self) -> Option<Piece> {
        let is_their_turn = self.typed.is_empty() || !self.has_answered;
        self.has_answered = is_their_turn && !self.answers.is_empty();
        if self.has_answered {
            Some(Piece::Answers(std::mem::take(&mut self.answers)))
        } else {
            self.typed.pop_front().map(Piece::Typed)
        }
    }

    /// Makes room again, once all of a piece is written. Gives the number of the last one that is.
    pub(super) fn finish(&mut self, piece: &Piece) -> u64 {
        match piece {
            Piece::Answers(bytes) => self.answers_waiting -= bytes.len(),
            Piece::Typed(bytes) => {
                self.typed_waiting -= bytes.len();
                self.written += 1;
            }
        }
        self.written
    }
}

/// As many answers as fit, and none of them cut. Each begins with an Escape, but `ESC \` is the end
/// of one.
fn whole_answers(answers: &[u8], room: usize) -> &[u8] {
    let begins = |at: usize| answers[at] == ESC && answers.get(at + 1) != Some(&b'\\');
    let end = if answers.len() <= room {
        answers.len()
    } else {
        (0..=room).rev().find(|&at| begins(at)).unwrap_or(0)
    };
    &answers[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &[u8] = b"\x1b[?6c";

    fn typed(text: &str) -> Option<Piece> {
        Some(Piece::Typed(text.into()))
    }

    #[test]
    fn pieces_come_out_as_they_went_in() -> Result<(), InputError> {
        let mut queue = Queue::default();
        assert!(queue.next().is_none());
        queue.add_typed(b"one".to_vec())?;
        queue.add_typed(b"two".to_vec())?;
        assert!(queue.next() == typed("one"));
        assert!(queue.next() == typed("two"));
        assert!(queue.next().is_none());
        Ok(())
    }

    #[test]
    fn answers_go_first_but_keys_get_their_turn() -> Result<(), InputError> {
        let mut queue = Queue::default();
        queue.add_typed(b"one".to_vec())?;
        queue.add_typed(b"two".to_vec())?;
        for key in ["one", "two"] {
            queue.add_answers(ANSWER);
            assert!(matches!(queue.next(), Some(Piece::Answers(_))));
            queue.add_answers(ANSWER);
            assert!(queue.next() == typed(key), "{key} does not wait forever");
        }
        for _ in 0..2 {
            queue.add_answers(ANSWER);
            assert!(matches!(queue.next(), Some(Piece::Answers(_))));
        }
        Ok(())
    }

    #[test]
    fn at_most_4_kib_of_answers_wait_and_each_of_them_is_whole() {
        let mut queue = Queue::default();
        // The end of this answer begins with an Escape as well, and there is room for that much.
        let name = b"\x1bP>|EvoMix 1.00\x1b\\";
        assert!(4096 % name.len() == name.len() - 1);
        queue.add_answers(&name.repeat(1000));
        let first = Piece::Answers(name.repeat(4096 / name.len()));
        assert!(queue.next().as_ref() == Some(&first), "as many as fit");

        // The first ones are still being written, so 16 bytes are left.
        queue.add_answers(&ANSWER.repeat(4));
        assert!(queue.next() == Some(Piece::Answers(ANSWER.repeat(3))));
        queue.add_answers(ANSWER);
        assert!(queue.next().is_none(), "4 KiB wait already");

        queue.finish(&first);
        queue.add_answers(ANSWER);
        assert!(queue.next() == Some(Piece::Answers(ANSWER.to_vec())));
    }

    #[test]
    fn at_most_1_mib_of_typed_text_waits() -> Result<(), InputError> {
        let mut queue = Queue::default();
        let half = vec![b'x'; 1 << 19];
        queue.add_typed(half.clone())?;
        let piece = queue.next().ok_or(InputError::Ended)?;
        queue.add_typed(half.clone())?;
        assert!(queue.add_typed(vec![b'y']) == Err(InputError::Full));

        queue.finish(&piece);
        queue.add_typed(vec![b'y'])?;
        assert!(queue.add_typed(half.clone()) == Err(InputError::Full));
        assert!(queue.next() == Some(Piece::Typed(half)));
        assert!(queue.next() == typed("y"), "what was refused is not there");
        Ok(())
    }

    #[test]
    fn a_message_is_never_too_long_and_every_piece_has_a_number() -> Result<(), InputError> {
        let mut queue = Queue::default();
        queue.add(vec![b'x'; 3 << 20]);
        assert!(queue.add_typed(b"y".to_vec()) == Err(InputError::Full));
        assert!(queue.added() == 1);
        queue.add_answers(ANSWER);
        let answer = queue.next().ok_or(InputError::Ended)?;
        assert!(queue.finish(&answer) == 0, "answers have no number");
        let message = queue.next().ok_or(InputError::Ended)?;
        assert!(queue.finish(&message) == 1);
        queue.add_typed(b"y".to_vec())?;
        assert!(queue.added() == 2);
        Ok(())
    }
}
