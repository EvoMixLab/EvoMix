//! What tools print is often meant for a terminal, which EvoMix is not.

/// What a person would have read in a terminal: without colors, links and other commands, and with
/// the last state of a line that was written several times.
pub fn plain(text: &str) -> String {
    let mut read = String::with_capacity(text.len());
    let mut line = 0;
    // After a `\r`, what comes next takes the place of the line.
    let mut begins_again = false;
    let mut rest = text;
    loop {
        let end = rest.find(char::is_control).unwrap_or(rest.len());
        let (words, others) = rest.split_at(end);
        let control = others.chars().next();
        if begins_again && (!words.is_empty() || control == Some('\t')) {
            read.truncate(line);
            begins_again = false;
        }
        read.push_str(words);
        let Some(control) = control else { return read };
        rest = &others[control.len_utf8()..];
        match control {
            '\u{1b}' => rest = after_command(rest),
            '\t' => read.push('\t'),
            '\n' => {
                read.push('\n');
                line = read.len();
                begins_again = false;
            }
            '\r' => begins_again = true,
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
            let end = ["\u{7}", "\u{1b}\\"].into_iter();
            let mut ended = end.filter_map(|end| rest.strip_prefix(end));
            ended.next().unwrap_or(rest)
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
