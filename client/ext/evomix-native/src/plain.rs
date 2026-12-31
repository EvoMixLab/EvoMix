//! What tools print is often meant for a terminal, which EvoMix is not.

use std::mem::take;

/// What a person would have read in a terminal: without colors, links and other commands, and with
/// the last state of a line that was written several times.
pub fn plain(text: &str) -> String {
    let mut lines = Lines::default();
    let mut rest = text;
    loop {
        let end = rest.find(char::is_control).unwrap_or(rest.len());
        let (words, others) = rest.split_at(end);
        lines.write(words);
        let Some(control) = others.chars().next() else {
            return lines.text;
        };
        rest = &others[control.len_utf8()..];
        match control {
            '\u{1b}' => {
                let after = after_command(rest);
                lines.obey(&rest[..rest.len() - after.len()]);
                rest = after;
            }
            '\t' => lines.write("\t"),
            '\n' => lines.end(),
            '\r' => lines.begins_again = true,
            '\u{8}' => lines.back += 1,
            _ => {}
        }
    }
}

/// What is in the terminal so far.
#[derive(Default)]
struct Lines {
    text: String,
    /// Where the last line begins.
    last: usize,
    /// What is written next takes the place of the last line.
    begins_again: bool,
    /// What is written next takes the place of so many characters.
    back: usize,
}

impl Lines {
    fn write(&mut self, words: &str) {
        if words.is_empty() {
            return;
        }
        if take(&mut self.begins_again) {
            self.text.truncate(self.last);
        }
        for _ in 0..take(&mut self.back) {
            if self.text.len() > self.last {
                self.text.pop();
            }
        }
        self.text.push_str(words);
    }

    fn end(&mut self) {
        self.text.push('\n');
        (self.begins_again, self.back) = (false, 0);
        self.last = self.text.len();
    }

    /// Progress that is done is often erased, and nothing takes its place.
    fn obey(&mut self, command: &str) {
        match command {
            "[G" | "[1G" => self.begins_again = true,
            "[2K" => self.text.truncate(self.last),
            "[K" | "[0K" | "[J" | "[0J" if self.begins_again => self.text.truncate(self.last),
            _ => {}
        }
    }
}

/// What follows a command for the terminal. `text` begins after the escape character.
fn after_command(text: &str) -> &str {
    let Some(kind) = text.chars().next().filter(|kind| !kind.is_control()) else {
        return text;
    };
    let rest = &text[kind.len_utf8()..];
    match kind {
        // Colors and movements.
        '[' => after_one(rest.trim_start_matches(|next| matches!(next, ' '..='?'))),
        // Titles and links. A command that never ends must not hide more than its line.
        ']' | 'P' | 'X' | '^' | '_' => {
            let end = rest.find(['\u{7}', '\u{1b}', '\n']);
            let rest = &rest[end.unwrap_or(rest.len())..];
            let ended = rest.strip_prefix('\u{7}');
            let ended = ended.or_else(|| rest.strip_prefix("\u{1b}\\"));
            ended.unwrap_or(rest)
        }
        // Character sets.
        ' '..='/' => after_one(rest.trim_start_matches(|next| matches!(next, ' '..='/'))),
        _ => rest,
    }
}

/// Without the first character, which ends a command.
fn after_one(text: &str) -> &str {
    let last = text.chars().next().filter(|last| !last.is_control());
    &text[last.map_or(0, char::len_utf8)..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_for_the_terminal_are_left_out() {
        for (written, read) in [
            ("\u{1b}[31merror\u{1b}[0m: no", "error: no"),
            ("\u{1b}[1;38;5;208mbold\u{1b}[K", "bold"),
            (
                "\u{1b}]8;;https://example.com\u{1b}\\link\u{1b}]8;;\u{1b}\\",
                "link",
            ),
            ("\u{1b}]0;title\u{7}text", "text"),
            ("\u{1b}(Btext\u{1b}=", "text"),
            ("a\u{7}\tb\u{8}", "a\tb"),
            ("ends with \u{1b}", "ends with "),
            ("ends with \u{1b}[", "ends with "),
            ("ends with \u{1b}[3", "ends with "),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
    }

    #[test]
    fn a_line_that_was_written_again_shows_its_last_state() {
        for (written, read) in [
            ("10%\r100%\n", "100%\n"),
            ("10%\r100%\r", "100%"),
            ("first\n10%\r\u{1b}[K100%\nlast", "first\n100%\nlast"),
            ("windows\r\nlines\r\n", "windows\nlines\n"),
            ("words\r\tindented", "\tindented"),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
    }

    #[test]
    fn what_was_written_over_is_gone() {
        for (written, read) in [
            ("N\u{8}NA\u{8}AM\u{8}ME\u{8}E", "NAME"),
            ("|\u{8}/\u{8}-\u{8}é\u{8}done", "done"),
            ("ab\u{8}\u{8}\n", "ab\n"),
            ("a\n\u{8}\u{8}b", "a\nb"),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
    }

    #[test]
    fn a_line_that_was_erased_is_gone() {
        for (written, read) in [
            ("10%\r\u{1b}[K\nlast", "\nlast"),
            (
                "|\u{1b}[1G\u{1b}[0K/\u{1b}[1G\u{1b}[0Kadded 5 packages",
                "added 5 packages",
            ),
            ("- load\u{1b}[2K\u{1b}[1Gdone\n", "done\n"),
            ("first\nsecond\u{1b}[2K", "first\n"),
            ("stays\u{1b}[K", "stays"),
            ("stays\u{1b}[1G", "stays"),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
    }

    #[test]
    fn a_command_that_never_ends_hides_no_other_line() {
        for (written, read) in [
            ("\u{1b}]0;title\nnext line", "\nnext line"),
            ("\u{1b}[31\nnext line", "\nnext line"),
            ("\u{1b}\nnext line", "\nnext line"),
            ("\u{1b}]0;ti\u{1b}[31mred", "red"),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
    }

    #[test]
    fn other_characters_stay() {
        let text = "naïve — Ελλάδα 🦀 [31m \\ ^ _";
        assert_eq!(plain(text), text);
    }
}
