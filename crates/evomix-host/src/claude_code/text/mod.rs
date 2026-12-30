//! The text of a message on its way to Claude Code: cleaned, checked, and recognized again.

use agent_client_protocol::v1::schema::ContentBlock;
use icu_normalizer::ComposingNormalizerBorrowed;
use icu_properties::props::{DefaultIgnorableCodePoint, GeneralCategory};
use icu_properties::{CodePointMapData, CodePointSetData};

use crate::acp::driver::DriverError;
use crate::acp::turn::format_prompt_text;

/// What opens and closes the wrapper around a long pasted text.
const PASTED_OPEN: &str = "<pasted_content id=\"";
const PASTED_CLOSE: &str = "</pasted_content id=\"";

/// Text that may go between the paste markers: no control characters that could end the paste,
/// and no direction marks that would make Claude Code hold the message back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CleanedText(String);

impl CleanedText {
    /// The text of the prompt's blocks, cleaned and checked, or why it cannot be sent.
    pub(crate) fn from_blocks(blocks: &[ContentBlock]) -> Result<Self, DriverError> {
        Self::new(&format_prompt_text(blocks))
    }

    fn new(raw: &str) -> Result<Self, DriverError> {
        let text = clean(raw);
        if !text.chars().any(is_visible) {
            return Err(DriverError::invalid_params(
                "The message is empty: nothing in it can be seen.",
            ));
        }
        check(&text)?;
        Ok(Self(text))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `reported` is the message `sent`: Claude Code changes a message on its way (a tab
/// becomes four spaces, trailing white space goes, letters are composed differently, invisible
/// characters go, and a long message gets the paste wrapper), so both sides are compared after
/// the same reduction. A message whose picture paths Claude Code turned into pictures comes back
/// with `[Image #1]` marks in front and the paths gone; it is recognized when the other words
/// stand in the sent text in the same order and a picture's path is missing.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "used when a prompt is matched with its UserPromptSubmit"
    )
)]
pub(crate) fn same_message(sent: &CleanedText, reported: &str) -> bool {
    if reduced(sent.as_str()) == reduced(reported) {
        return true;
    }
    let Some(after_marks) = picture_marks_end(reported) else {
        return false;
    };
    let mut remaining = words(&reported[after_marks..]).into_iter();
    let mut expected = remaining.next();
    let mut picture_missing = false;
    for word in words(sent.as_str()) {
        if expected.as_deref() == Some(word.as_str()) {
            expected = remaining.next();
        } else if ends_with_picture(&word) {
            picture_missing = true;
        }
    }
    expected.is_none() && picture_missing
}

/// Where the `[Image #1][Image #2]` marks at the start of `text` end, if any stand there.
fn picture_marks_end(text: &str) -> Option<usize> {
    let mut end = 0;
    let mut found = false;
    loop {
        let rest = &text[end..];
        let trimmed = rest.trim_start_matches(char::is_whitespace);
        let start = end + rest.len() - trimmed.len();
        match image_mark(&text[start..]) {
            Some(length) => {
                end = start + length;
                found = true;
            }
            None => return found.then_some(end),
        }
    }
}

/// The length of an `[Image #12]` mark at the start of `text`, if one stands there.
fn image_mark(text: &str) -> Option<usize> {
    let rest = text.strip_prefix("[Image #")?;
    let digits = rest
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits == 0 || !rest[digits..].starts_with(']') {
        return None;
    }
    Some(text.len() - rest.len() + digits + 1)
}

/// The words of `text`: NFC, the paste wrapper's tags become spaces, split at white space, and
/// control and invisible characters go.
fn words(text: &str) -> Vec<String> {
    let normalized = ComposingNormalizerBorrowed::new_nfc().normalize(text);
    let mut words = Vec::new();
    let mut word = String::new();
    let mut rest: &str = &normalized;
    while let Some(character) = rest.chars().next() {
        if let Some(tag) = pasted_tag(rest) {
            rest = &rest[tag..];
            push_word(&mut words, &mut word);
            continue;
        }
        rest = &rest[character.len_utf8()..];
        if character.is_whitespace() {
            push_word(&mut words, &mut word);
        } else if !character.is_control() && !is_ignorable(character) {
            word.push(character);
        }
    }
    push_word(&mut words, &mut word);
    words
}

fn push_word(words: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

/// Whether `word` names a picture: it ends in `.png`, `.jpg`, `.jpeg`, `.gif` or `.webp`, perhaps
/// with a quotation mark behind it.
fn ends_with_picture(word: &str) -> bool {
    let lowered = word.to_lowercase();
    let without_quote = lowered
        .strip_suffix('"')
        .or_else(|| lowered.strip_suffix('\''))
        .unwrap_or(&lowered);
    [".png", ".jpg", ".jpeg", ".gif", ".webp"]
        .iter()
        .any(|extension| without_quote.ends_with(extension))
}

/// NFC, without the paste wrapper's tags, white space, control characters and invisible characters.
fn reduced(text: &str) -> String {
    let normalized = ComposingNormalizerBorrowed::new_nfc().normalize(text);
    let mut result = String::with_capacity(normalized.len());
    let mut rest: &str = &normalized;
    while let Some(character) = rest.chars().next() {
        if let Some(tag) = pasted_tag(rest) {
            rest = &rest[tag..];
            continue;
        }
        rest = &rest[character.len_utf8()..];
        if !character.is_whitespace() && !character.is_control() && !is_ignorable(character) {
            result.push(character);
        }
    }
    result
}

/// The length of a `<pasted_content id="xxxx">` or `</pasted_content id="xxxx">` tag at the start
/// of `text`, if one stands there.
fn pasted_tag(text: &str) -> Option<usize> {
    let rest = text
        .strip_prefix(PASTED_OPEN)
        .or_else(|| text.strip_prefix(PASTED_CLOSE))?;
    let digits = rest
        .find(|character: char| !character.is_ascii_hexdigit())
        .unwrap_or(rest.len());
    if digits == 0 || !rest[digits..].starts_with("\">") {
        return None;
    }
    Some(text.len() - rest.len() + digits + 2)
}

/// Whether one can see `character`: it is neither white space nor invisible.
fn is_visible(character: char) -> bool {
    !character.is_whitespace() && !is_ignorable(character)
}

/// Line breaks become LF; control characters other than LF and TAB go (above all ESC, which could
/// end the paste); direction marks go, because Claude Code would hold the message back.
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
            '\u{85}' => text.push('\n'),
            '\n' | '\t' => text.push(character),
            other if other.is_control() || is_direction_mark(other) => {}
            other => text.push(other),
        }
    }
    text
}

/// Marks of writing direction that Claude Code takes out itself, and then holds the message for
/// review instead of sending it.
fn is_direction_mark(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Characters that cannot be seen: those of the category `Cf` and those with the property
/// `Default_Ignorable_Code_Point`. Claude Code removes them itself, so they do not count in front
/// of a command nor in the comparison of a sent message.
fn is_ignorable(character: char) -> bool {
    CodePointMapData::<GeneralCategory>::new().get(character) == GeneralCategory::Format
        || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(character)
}

/// Refuses text that Claude Code would run as a command instead of sending to the model. Claude
/// Code removes invisible characters wherever they stand, so the checks look at the text without
/// them.
fn check(text: &str) -> Result<(), DriverError> {
    let seen: String = text
        .chars()
        .filter(|character| !is_ignorable(*character))
        .collect();
    if seen.starts_with('!') {
        return Err(DriverError::invalid_params(
            "A message that starts with ! would run as a shell command in Claude Code. Remove the ! to send it as a message.",
        ));
    }
    if is_command(seen.trim_start()) {
        return Err(DriverError::invalid_params(
            "A message that starts with a slash command is not supported yet. Send it as plain text without the command.",
        ));
    }
    Ok(())
}

/// Whether Claude Code would take this text as one of its own commands: a slash, a command name
/// of letters, digits, `:`, `_` or `-`, then white space or the end, or a lone slash.
fn is_command(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('/') else {
        return false;
    };
    let name_end = rest
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, ':' | '_' | '-'))
        })
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(name_end);
    if !(after.is_empty() || after.starts_with(char::is_whitespace)) {
        return false;
    }
    !name.is_empty() || after.trim().is_empty()
}

#[cfg(test)]
mod tests;
