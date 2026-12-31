//! What tools print is often meant for a terminal, which EvoMix is not.

use std::mem::take;

/// What a person would have read in a terminal: without colors, links and other commands, and with
/// the last state of lines that were written several times.
pub fn plain(text: &str) -> String {
    let mut screen = Screen::default();
    let mut rest = text;
    loop {
        let end = rest.find(char::is_control).unwrap_or(rest.len());
        let (words, others) = rest.split_at(end);
        screen.write(words);
        let Some(control) = others.chars().next() else {
            return screen.lines.join("\n");
        };
        rest = &others[control.len_utf8()..];
        match control {
            '\u{1b}' => {
                let after = after_command(rest);
                screen.obey(&rest[..rest.len() - after.len()]);
                rest = after;
            }
            '\t' => screen.write("\t"),
            '\n' | '\u{b}' | '\u{c}' => screen.end_line(),
            '\r' => screen.begins_again = true,
            '\u{8}' => screen.back += 1,
            _ => {}
        }
    }
}

/// A terminal has an end, and "[999B" goes there.
const LINES_BELOW: usize = 24;

/// What is in the terminal so far.
struct Screen {
    lines: Vec<String>,
    /// The number of the line that is written now. It can be below the last one.
    current: usize,
    /// What is written next takes the place of the line.
    begins_again: bool,
    /// What is written next takes the place of so many characters.
    back: usize,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            lines: vec![String::new()],
            current: 0,
            begins_again: false,
            back: 0,
        }
    }
}

impl Screen {
    fn write(&mut self, words: &str) {
        if !words.is_empty() {
            self.erase_rest();
            self.begins_again = false;
            self.fill_up();
            self.lines[self.current].push_str(words);
        }
    }

    /// Adds the lines down to the current one.
    fn fill_up(&mut self) {
        let count = self.lines.len().max(self.current + 1);
        self.lines.resize(count, String::new());
    }

    /// Erases what stands behind the place where the next words go.
    fn erase_rest(&mut self) {
        let back = take(&mut self.back);
        let Some(line) = self.lines.get_mut(self.current) else {
            return;
        };
        if self.begins_again {
            line.clear();
        }
        for _ in 0..back {
            line.pop();
        }
    }

    fn begin(&mut self, line: usize) {
        (self.current, self.begins_again, self.back) = (line, true, 0);
    }

    fn end_line(&mut self) {
        self.begin(self.current + 1);
        self.fill_up();
    }

    /// Progress goes back to earlier lines, and is often erased when it is done.
    fn obey(&mut self, command: &str) {
        let Some((number, kind)) = parts(command) else {
            return;
        };
        let count = number.parse().unwrap_or(1).max(1);
        let above = self.current.saturating_sub(count);
        let end = self.lines.len() - 1 + LINES_BELOW;
        let below = self.current.saturating_add(count).min(end);
        match (number, kind) {
            ("" | "0" | "1", 'G') => self.begins_again = true,
            (_, 'A') => (self.current, self.back) = (above, 0),
            (_, 'B') => (self.current, self.back) = (below, 0),
            (_, 'E') => self.begin(below),
            (_, 'F') => self.begin(above),
            ("1" | "2", 'K') => {
                if let Some(line) = self.lines.get_mut(self.current) {
                    line.clear();
                }
            }
            ("" | "0", 'K') => self.erase_rest(),
            ("" | "0", 'J') => {
                self.erase_rest();
                self.lines.truncate(self.current + 1);
            }
            _ => {}
        }
    }
}

/// The number and the last character of a command such as "[2K".
fn parts(command: &str) -> Option<(&str, char)> {
    let command = command.strip_prefix('[')?;
    let kind = command.chars().next_back()?;
    Some((&command[..command.len() - kind.len_utf8()], kind))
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
            ("a\nbc\u{8}\u{1b}[Ad", "ad\nbc"),
            ("a\nbc\u{1b}[A\u{8}\u{1b}[Bd", "a\nbcd"),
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
            ("10%\r\u{1b}[J\nlast", "\nlast"),
            ("10%\u{1b}[G\u{1b}[0J\nlast", "\nlast"),
            ("| a\u{1b}[0G/ a", "/ a"),
            ("name\u{8}\u{1b}[K", "nam"),
            ("10%\u{1b}[1K", ""),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
    }

    #[test]
    fn progress_on_several_lines_shows_its_last_state() {
        for (written, read) in [
            ("a\nb\n\u{1b}[1A\u{1b}[2K\u{1b}[Gc\n", "a\nc\n"),
            (
                "a 10%\nb 10%\n\u{1b}[2Aa 90%\nb 80%\n\u{1b}[2A\u{1b}[Ka 100%\n\u{1b}[Kb 100%\nend",
                "a 100%\nb 100%\nend",
            ),
            ("one\ntwo\nthree\n\u{1b}[3F\u{1b}[Jdone\n", "done\n"),
            ("one\ntwo\r\u{1b}[AONE\n\nthree", "ONE\ntwo\nthree"),
            ("one\ntwo\n\u{1b}[2F1\u{1b}[1E2\u{1b}[1B\r3", "1\n2\n3"),
            ("first\n\u{1b}[9Alast", "last\n"),
            ("one\ntwo\u{1b}[FONE", "ONE\ntwo"),
            ("one\n\u{1b}[0AONE", "ONE\n"),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
    }

    #[test]
    fn a_line_can_begin_below_the_last_one() {
        for (written, read) in [
            ("one\ntwo\u{1b}[Ethree", "one\ntwo\nthree"),
            ("one\u{b}two\u{c}three", "one\ntwo\nthree"),
            ("one\u{1b}[3B four", "one\n\n\n four"),
            ("one\n\u{1b}[2B\u{1b}[2Atwo", "one\ntwo"),
            ("one\n\u{1b}[4Esix\u{1b}[2Afour", "one\n\n\nfour\n\nsix"),
            ("one\u{1b}[2B\nfour", "one\n\n\nfour"),
            ("one\u{1b}[2B\r\u{1b}[2Kthree", "one\n\nthree"),
            ("one\u{1b}[2B\u{1b}[Jthree", "one\n\nthree"),
            ("one\u{1b}[2B\r\u{1b}[K", "one"),
            ("one\n\u{1b}[9B", "one\n"),
        ] {
            assert_eq!(plain(written), read, "{written:?}");
        }
        let end = plain("one\n\u{1b}[999B\u{1b}[999Btwo");
        assert_eq!(end, format!("one\n{}two", "\n".repeat(LINES_BELOW)));
        assert_eq!(plain("\u{1b}[999B\n\n").len(), LINES_BELOW + 2);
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
