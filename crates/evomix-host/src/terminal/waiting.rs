//! What people type while a message goes in. Only text waits, because nobody knows what a key would
//! do later.

use evomix_protocol::terminal::Input;
use unicode_width::UnicodeWidthChar;

use super::input::clean;

/// The joiner that holds the letters of an emoji together.
const JOINER: char = '\u{200d}';

#[derive(Default)]
pub(super) struct Waiting {
    text: String,
}

impl Waiting {
    pub(super) fn add(&mut self, input: &Input) {
        match input {
            Input::Keys(keys) => self.add_keys(keys),
            Input::LineBreak => self.text.push('\n'),
            Input::Paste(text) => self.text.push_str(&clean(text)),
            Input::Mouse { .. } => {}
        }
    }

    /// In bytes.
    pub(super) fn len(&self) -> usize {
        self.text.len()
    }

    /// The text. Nothing waits after that.
    pub(super) fn take(&mut self) -> String {
        std::mem::take(&mut self.text)
    }

    fn add_keys(&mut self, keys: &str) {
        // What an Escape begins is a key for the program, and no text.
        for letter in keys.chars().take_while(|&letter| letter != '\x1b') {
            match letter {
                '\r' => self.text.push('\n'),
                '\x7f' => self.take_letter(),
                _ if letter.is_control() => {}
                _ => self.text.push(letter),
            }
        }
    }

    /// Takes away the last letter, with the marks and joined letters that belong to it.
    fn take_letter(&mut self) {
        let Some(mut removed) = self.text.pop() else {
            return;
        };
        while let Some(before) = self.text.chars().next_back() {
            if !(is_mark(removed) || before == JOINER) {
                break;
            }
            self.text.pop();
            removed = before;
        }
    }
}

/// Whether a letter belongs to the one before it. A skin tone has a width of its own, so it is
/// named here.
fn is_mark(letter: char) -> bool {
    letter == JOINER || ('\u{1f3fb}'..='\u{1f3ff}').contains(&letter) || letter.width() == Some(0)
}

#[cfg(test)]
mod tests {
    use evomix_protocol::terminal::{Button, Cell, Input, MouseAction};

    use super::Waiting;

    fn keys(text: &str) -> Input {
        Input::Keys(text.to_owned())
    }

    #[test]
    fn only_text_waits() {
        let press = MouseAction::Press(Button::Left);
        let click = Input::Mouse {
            action: press,
            at: Cell { column: 0, row: 0 },
            shift: false,
            option: false,
            control: false,
        };
        let inputs = [
            keys("a"),
            keys("\x1b[A"),
            keys("\r"),
            keys("\t"),
            keys("\x03"),
            keys("b"),
            keys("\x7f"),
            Input::Paste("c\r\nd".to_owned()),
            Input::LineBreak,
            click,
            keys("e\x1b[A"),
        ];
        let mut waiting = Waiting::default();
        for input in &inputs {
            waiting.add(input);
        }
        assert!(waiting.len() == "a\nc\nd\ne".len(), "the length in bytes");
        assert!(waiting.take() == "a\nc\nd\ne", "only text waits");
        assert!(waiting.len() == 0, "nothing waits after take");
    }

    #[test]
    fn backspace_takes_a_whole_letter() {
        let letters = [
            "e\u{301}",
            "\u{4e16}",
            "\u{1f44b}\u{1f3fd}",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        ];
        for (index, letter) in letters.into_iter().enumerate() {
            let mut waiting = Waiting::default();
            waiting.add(&keys("x"));
            waiting.add(&keys(letter));
            waiting.add(&keys("\x7f"));
            assert!(waiting.take() == "x", "case {index}");
        }
    }

    #[test]
    fn backspace_with_nothing_there_does_nothing() {
        let mut waiting = Waiting::default();
        waiting.add(&keys("\x7f"));
        assert!(waiting.len() == 0, "nothing to take away");
    }
}
