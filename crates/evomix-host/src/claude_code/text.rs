//! The text of a message on its way to Claude Code: cleaned, checked, and safe inside a paste.

use agent_client_protocol::v1::schema::ContentBlock;

use crate::acp::driver::DriverError;
use crate::acp::turn::format_prompt_text;

/// Text that may go between the paste markers: no control characters, no invisible ones that
/// Claude Code would remove itself, and newlines in one form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CleanedText(String);

impl CleanedText {
    /// The text of the prompt's blocks, cleaned and checked, or why it cannot be sent.
    pub(crate) fn from_blocks(blocks: &[ContentBlock]) -> Result<Self, DriverError> {
        Self::new(&format_prompt_text(blocks))
    }

    fn new(raw: &str) -> Result<Self, DriverError> {
        let text = clean(raw);
        if text.is_empty() {
            return Err(DriverError::invalid_params(
                "The message is empty once characters Claude Code cannot take are removed.",
            ));
        }
        check(&text)?;
        Ok(Self(text))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Replaces CRLF and CR with LF, and drops control characters (but LF and TAB) and the invisible
/// characters Claude Code removes itself, which would make it hold the message back for review.
fn clean(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                text.push('\n');
            }
            '\n' | '\t' => text.push(character),
            other if other.is_control() || is_invisible(other) => {}
            other => text.push(other),
        }
    }
    text
}

/// Characters that Claude Code takes out of a message itself, then puts the message back for review
/// instead of sending it. ZWNJ and ZWJ stay: scripts and emoji need them.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{061C}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// Refuses text that Claude Code would run as a command instead of sending to the model.
fn check(text: &str) -> Result<(), DriverError> {
    if text.starts_with('!') {
        return Err(DriverError::invalid_params(
            "A message that starts with ! would run as a shell command in Claude Code. Remove the ! to send it as a message.",
        ));
    }
    if is_command(text.trim_start()) {
        return Err(DriverError::invalid_params(
            "A message that starts with a slash command is not supported yet. Send it as plain text without the command.",
        ));
    }
    Ok(())
}

/// Whether Claude Code would take this text as one of its own commands, or as a lone slash that
/// waits for a path.
fn is_command(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('/') else {
        return false;
    };
    if rest.chars().next().is_none_or(char::is_whitespace) {
        return true;
    }
    let name_end = rest
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, ':' | '_' | '-'))
        })
        .unwrap_or(rest.len());
    rest[name_end..]
        .chars()
        .next()
        .is_none_or(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use agent_client_protocol::v1::schema::{ContentBlock, TextContent};

    use super::*;
    use crate::acp::driver::DriverErrorKind;

    fn cleaned(raw: &str) -> Option<String> {
        CleanedText::new(raw).ok().map(|text| text.0)
    }

    fn refused(raw: &str) -> bool {
        matches!(CleanedText::new(raw), Err(error) if error.kind == DriverErrorKind::InvalidParams)
    }

    #[test]
    fn newlines_come_in_one_form_and_control_characters_go() {
        let raw = "a\r\nb\rc\td\x00e\x07f\x1b[201~g\x7fh\u{85}i";
        assert_eq!(cleaned(raw).as_deref(), Some("a\nb\nc\tdef[201~ghi"));
    }

    #[test]
    fn the_paste_markers_cannot_survive_cleaning() {
        let Some(text) = cleaned("x\x1b[201~y\x1b[200~z") else {
            panic!("the text was refused");
        };
        assert_eq!(text, "x[201~y[200~z");
        assert!(!text.contains('\x1b'));
    }

    #[test]
    fn the_invisible_characters_claude_code_removes_are_taken_out() {
        let raw = "\u{200B}a\u{FEFF}b\u{061C}c\u{200E}d\u{200F}e\u{202A}f\u{202E}g\u{2066}h\u{2069}i\u{E0041}j";
        assert_eq!(cleaned(raw).as_deref(), Some("abcdefghij"));
    }

    #[test]
    fn the_joiners_of_scripts_and_emoji_stay() {
        let raw =
            "\u{646}\u{645}\u{6cc}\u{200C}\u{62e} \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(cleaned(raw).as_deref(), Some(raw));
    }

    #[test]
    fn a_message_with_nothing_left_after_cleaning_is_refused() {
        for raw in ["", "\u{200B}\u{FEFF}", "\x00\x07\x1b", "\u{202E}\u{2066}"] {
            assert!(refused(raw), "{raw:?}");
        }
    }

    #[test]
    fn a_shell_command_is_refused_only_as_the_very_first_character() {
        for raw in ["!ls", "!", "!echo hi\n"] {
            assert!(refused(raw), "{raw:?}");
        }
        for raw in [
            " !ls",
            "\t!ls",
            "\n!ls",
            "\u{a0}!ls",
            "\u{3000}!ls",
            "say !hello",
        ] {
            assert!(!refused(raw), "{raw:?}");
            assert!(cleaned(raw).is_some(), "{raw:?}");
        }
    }

    #[test]
    fn a_slash_command_or_a_lone_slash_is_refused() {
        for raw in [
            "/",
            "/ ",
            " /",
            "\u{a0}/",
            "/status",
            " /status",
            "\u{a0}/status",
            "\t/status",
            "/status\u{3000}now",
            "/status now",
            "/clear\nmore",
            "/status\n",
            "/status\r\n",
        ] {
            assert!(refused(raw), "{raw:?}");
        }
        for raw in ["/usr/bin/env", "/etc/hosts", "see /status", "@src/main.rs"] {
            assert!(!refused(raw), "{raw:?}");
        }
    }

    #[test]
    fn the_blocks_are_joined_and_cleaned() {
        let blocks = vec![
            ContentBlock::Text(TextContent::new("first\u{200B}")),
            ContentBlock::Text(TextContent::new("second")),
        ];
        let text = CleanedText::from_blocks(&blocks);
        assert_eq!(text.map(|text| text.0), Ok("first\nsecond".to_owned()));
    }
}
