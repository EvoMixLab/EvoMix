//! What Claude Code does with a prompt: which prompts it refuses, and which paths it reads.

use std::borrow::Cow;

/// The reason a prompt is refused, or `None` when Claude Code takes it as an ordinary message.
pub(crate) fn refusal(text: &str) -> Option<&'static str> {
    let seen = without_invisible(text);
    if seen.trim().is_empty() {
        return Some("the message has nothing that can be seen");
    }
    if seen.starts_with('!') {
        return Some("a message that starts with ! is run by Claude Code as a shell command");
    }
    let command = seen.trim_start().strip_prefix('/')?;
    let name_len = command
        .find(|character: char| !is_command_character(character))
        .unwrap_or(command.len());
    let (name, rest) = command.split_at(name_len);
    if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    if !name.is_empty() {
        return Some("a slash command runs without a hook and can open a menu nobody sees");
    }
    rest.trim()
        .is_empty()
        .then_some("a lone / opens a command menu that nobody sees")
}

/// Drops the characters that Claude Code removes before it reads a message, keeping white space.
fn without_invisible(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_whitespace() || !is_invisible(*character))
        .collect()
}

pub(crate) fn is_invisible(character: char) -> bool {
    character.is_control()
        || INVISIBLE_RANGES
            .iter()
            .any(|&(first, last)| (first..=last).contains(&u32::from(character)))
}

/// The marks of writing direction. Claude Code holds a message that has one, so the driver takes them out before the paste.
pub(crate) fn is_direction_mark(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// The text that Claude Code reads for a path: a blank before an `@` makes it read the file that the
/// `@` names, so such a path goes as a `file://` address with `%` and `@` encoded.
pub(crate) fn plain_or_address(path: &str) -> Cow<'_, str> {
    if !has_mention(path) {
        return Cow::Borrowed(path);
    }
    let encoded = path.replace('%', "%25").replace('@', "%40");
    Cow::Owned(format!("{FILE_SCHEME}{encoded}"))
}

/// Whether an `@` stands at the start or right behind white space, or behind characters that Claude Code removes.
pub(crate) fn has_mention(text: &str) -> bool {
    let mut can_start = true;
    text.chars().any(|character| {
        let starts = can_start && character == '@';
        can_start = character.is_whitespace() || is_invisible(character);
        starts
    })
}

pub(crate) const FILE_SCHEME: &str = "file://";

fn is_command_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, ':' | '_' | '-')
}

/// Format characters (Cf) and default-ignorable code points, as ranges copied from the Unicode tables.
const INVISIBLE_RANGES: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x0890, 0x0891),
    (0x08E2, 0x08E2),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x206F),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF0, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x13438),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
];

#[cfg(test)]
mod tests {
    use super::refusal;

    #[test]
    fn a_bang_at_the_start_is_refused_even_behind_invisible_characters() {
        assert!(refusal("!ls").is_some());
        assert!(
            refusal("\u{200b}!ls").is_some(),
            "a zero-width space in front does not count"
        );
        assert!(
            refusal("\u{1b}!ls").is_some(),
            "a control character in front does not count"
        );
    }

    #[test]
    fn a_bang_behind_white_space_is_an_ordinary_message() {
        assert!(refusal(" !ls").is_none());
        assert!(refusal("\t!ls").is_none());
        assert!(refusal("\n!ls").is_none());
        assert!(refusal("ls !").is_none());
    }

    #[test]
    fn a_slash_command_is_refused_also_behind_white_space_and_invisible_characters() {
        assert!(refusal("/clear").is_some());
        assert!(refusal("  /clear now").is_some());
        assert!(refusal("\u{feff}/help").is_some());
        assert!(refusal("/\u{200b}clear").is_some());
        assert!(refusal("/a:b-c_1").is_some());
    }

    #[test]
    fn a_path_or_a_slash_inside_text_is_an_ordinary_message() {
        assert!(refusal("/usr/bin/env").is_none());
        assert!(refusal("/ is the root").is_none());
        assert!(refusal("see /clear").is_none());
        assert!(refusal("a/b").is_none());
    }

    #[test]
    fn a_lone_slash_is_refused() {
        assert!(refusal("/").is_some());
        assert!(refusal("  /  ").is_some());
    }

    #[test]
    fn a_message_with_nothing_visible_is_refused() {
        assert!(refusal("").is_some());
        assert!(refusal(" \n\t").is_some());
        assert!(refusal("\u{200b}\u{2060}").is_some());
        assert!(refusal("\u{1b}").is_some());
    }

    #[test]
    fn visible_text_in_any_script_is_an_ordinary_message() {
        assert!(refusal("hello").is_none());
        assert!(refusal("سلام").is_none());
        assert!(refusal("👍").is_none());
    }
}
