//! What people type while a message goes in. Only text waits, because nobody knows what a key would
//! do later.

use evomix_protocol::terminal::Input;
use unicode_segmentation::UnicodeSegmentation;

use super::input::clean;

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
                '\r' | '\n' => self.text.push('\n'),
                '\x7f' => self.take_letter(),
                _ if letter.is_control() => {}
                _ => self.text.push(letter),
            }
        }
    }

    /// Takes away the last letter, with everything that belongs to it.
    fn take_letter(&mut self) {
        if let Some((start, _)) = self.text.grapheme_indices(true).next_back() {
            self.text.truncate(start);
        }
    }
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
            keys("b"),
            // Ctrl+J is the line break of Claude Code.
            keys("\n"),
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
        assert!(
            waiting.len() == "a\nb\nc\nd\ne".len(),
            "the length in bytes"
        );
        assert!(waiting.take() == "a\nb\nc\nd\ne", "only text waits");
        assert!(waiting.len() == 0, "nothing waits after take");
    }

    #[test]
    fn backspace_takes_a_whole_letter() {
        let letters = [
            "e\u{301}",
            "\u{4e16}",
            "\u{1f44b}\u{1f3fd}",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
            "\u{1f469}\u{1f3fd}\u{200d}\u{2695}\u{fe0f}",
            "\u{1f441}\u{fe0f}\u{200d}\u{1f5e8}\u{fe0f}",
            // A flag, and a vowel that has a column of its own.
            "\u{1f1e9}\u{1f1ea}",
            "\u{915}\u{93f}",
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
    fn backspace_takes_no_more_than_the_last_letter() {
        let cases = [
            // In some scripts a word can end with a joiner.
            ("\u{d28}\u{d4d}\u{200d} ", "\u{d28}\u{d4d}\u{200d}"),
            ("\u{647}\u{200d}\u{60c}", "\u{647}\u{200d}"),
            ("\u{d28}\u{d4d}\u{200d}\u{1f600}", "\u{d28}\u{d4d}\u{200d}"),
            // A mark without a letter in front of it.
            ("a\r\u{301}", "a\n"),
            ("\u{1f1e9}\u{1f1ea}\u{1f1eb}\u{1f1f7}", "\u{1f1e9}\u{1f1ea}"),
            // The blank between two words of Khmer cannot be seen, but it is a letter of its own.
            ("a\u{200b}", "a"),
            ("a\u{ad}", "a"),
        ];
        for (index, (typed, left)) in cases.into_iter().enumerate() {
            let mut waiting = Waiting::default();
            waiting.add(&keys(typed));
            waiting.add(&keys("\x7f"));
            assert!(waiting.take() == left, "case {index}");
        }
    }

    #[test]
    fn backspace_with_nothing_there_does_nothing() {
        let mut waiting = Waiting::default();
        waiting.add(&keys("\x7f"));
        assert!(waiting.len() == 0, "nothing to take away");
    }
}
