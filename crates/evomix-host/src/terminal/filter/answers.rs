//! The answers that may go to the program.

/// The answers of the emulator that may pass. A `#` stands for one or more digits.
const SHAPES: [&str; 7] = [
    "\x1b[?6c",
    "\x1b[>0;#;1c",
    "\x1b[0n",
    "\x1b[#;#R",
    "\x1b[8;#;#t",
    "\x1b[?#;#$y",
    "\x1b[#;#$y",
];

/// Whether an answer of the emulator may go to the program. An answer arrives as if somebody had
/// typed it, so it must never carry text that the program has chosen.
pub(in crate::terminal) fn may_pass(answer: &str) -> bool {
    SHAPES
        .iter()
        .any(|shape| matches_shape(answer.as_bytes(), shape.as_bytes()))
}

fn matches_shape(mut text: &[u8], mut shape: &[u8]) -> bool {
    while let Some((&first, rest)) = shape.split_first() {
        if first == b'#' {
            let digits = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
            if digits == 0 {
                return false;
            }
            text = &text[digits..];
        } else {
            let Some((&next, after)) = text.split_first() else {
                return false;
            };
            if next != first {
                return false;
            }
            text = after;
        }
        shape = rest;
    }
    text.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn may_pass_knows_only_the_answers_to_the_questions() {
        let answers = [
            "\x1b[?6c",
            "\x1b[>0;2600;1c",
            "\x1b[0n",
            "\x1b[1;1R",
            "\x1b[8;50;200t",
            "\x1b[?2026;2$y",
            "\x1b[?1016;0$y",
            "\x1b[4;2$y",
        ];
        for answer in answers {
            assert!(may_pass(answer));
            for at in 0..=answer.len() {
                let mut changed = answer.to_owned();
                changed.insert(at, 'x');
                assert!(!may_pass(&changed), "an answer with a letter at {at}");
            }
        }
        for answer in [
            "\x1b[?0u",
            "\x1b]52;c;aGk=\x07",
            "\x1b[4;72;160t",
            "\x1b[>0;;1c",
            "\x1b[;1R",
        ] {
            assert!(!may_pass(answer), "a sequence that is not an answer");
        }
    }
}
