//! What belongs to an emoji, although nobody sees it by itself.
//!
//! WITHOUT_COLOR and WRESTLERS come from measurements of macOS, not from Unicode: macOS draws no
//! color of skin after these pictures, except for WRESTLERS in front of a sign for women or men.
//! The measurements of macOS 14.0 used the text engine of macOS 26.5.2.

use icu_properties::CodePointSetData;
use icu_properties::props::{EmojiModifierBase, EmojiPresentation, ExtendedPictographic};

pub(super) const JOINER: char = '\u{200d}';
const EMOJI_STYLE: char = '\u{fe0f}';
const KEYCAP: &str = "\u{fe0f}\u{20e3}";
/// A color of skin changes nothing in them, in macOS 14.0 or in a later version.
const WITHOUT_COLOR: [char; 5] = ['🏂', '👪', '👯', '🛌', '🧟'];
/// The same is true for these, but only in front of a sign for women or men.
const WRESTLERS: char = '🤼';
const SIGNS: [&str; 2] = ["\u{200d}♀\u{fe0f}", "\u{200d}♂\u{fe0f}"];

/// How many bytes at the start are one emoji, with its parts.
pub(super) fn leading_emoji(text: &str) -> usize {
    let key = text.strip_prefix(|first| matches!(first, '0'..='9' | '#' | '*'));
    if key.is_some_and(|rest| rest.starts_with(KEYCAP)) {
        return 1 + KEYCAP.len();
    }
    leading_picture(text)
}

/// The same for one picture with its style or its color of skin.
fn leading_picture(text: &str) -> usize {
    let mut characters = text.chars();
    let Some(first) = characters.next().filter(|first| is_pictograph(*first)) else {
        return 0;
    };
    let picture = &text[..first.len_utf8()];
    let second = characters.next().filter(|second| {
        let after = characters.as_str();
        // The picture is the first character alone, so no link stands at its end.
        let front = Front {
            picture,
            last: Some(first),
            ends_with_flag: false,
        };
        match *second {
            EMOJI_STYLE => is_text(first) && !after.starts_with(is_color),
            color => is_color(color) && takes_color(first) && !is_lost_color(front, color, after),
        }
    });
    picture.len() + second.map_or(0, char::len_utf8)
}

/// The text in front of a position, without the links at its end.
#[derive(Clone, Copy)]
pub(super) struct Front<'text> {
    picture: &'text str,
    /// The last character, links included.
    last: Option<char>,
    /// Whether the picture ends with a flag, which is a pair of regional indicators.
    ends_with_flag: bool,
}

/// Reads a text once from the start, so that a long run of links costs no more than its length.
/// Positions must never go back.
#[derive(Default)]
pub(super) struct Reader {
    read: usize,
    /// The end of the last character that is not a link.
    end: usize,
    last: Option<char>,
    /// Whether a regional indicator waits for a partner, when the run of indicators has an odd length.
    unpaired: bool,
    ends_with_flag: bool,
}

impl Reader {
    /// The text in front of `at`, which is not smaller than the position of the call before.
    pub(super) fn front<'text>(&mut self, text: &'text str, at: usize) -> Front<'text> {
        for (index, character) in text[self.read..at].char_indices() {
            self.read_char(character, self.read + index + character.len_utf8());
        }
        self.read = at;
        Front {
            picture: &text[..self.end],
            last: self.last,
            ends_with_flag: self.ends_with_flag,
        }
    }

    fn read_char(&mut self, character: char, end: usize) {
        self.last = Some(character);
        if is_link(character) {
            // A link ends a run of regional indicators, but the picture in front of it stays.
            self.unpaired = false;
            return;
        }
        self.end = end;
        self.ends_with_flag = false;
        if !is_regional_indicator(character) {
            self.unpaired = false;
        } else if self.unpaired {
            self.unpaired = false;
            self.ends_with_flag = true;
        } else {
            self.unpaired = true;
        }
    }
}

/// Whether a color of skin shows nothing, or gets a mark, behind `front`, the text up to it.
pub(super) fn is_lost_color(front: Front, color: char, after: &str) -> bool {
    if !is_color(color) {
        return false;
    }
    let picture = front.picture;
    picture.ends_with(WITHOUT_COLOR)
        || picture.ends_with(WRESTLERS) && SIGNS.iter().any(|sign| after.starts_with(sign))
        || is_color_without_sequence(front)
}

fn is_color(character: char) -> bool {
    matches!(character, '🏻'..='🏿')
}

/// A sign of style, a joiner or a color of skin: a color behind these stays attached to a picture.
fn is_link(character: char) -> bool {
    matches!(character, JOINER | '\u{fe0e}' | EMOJI_STYLE) || is_color(character)
}

/// A color behind an emoji that takes none, such as a heart, or behind a flag or a tag, has no
/// sequence in Unicode (item 4.3).
fn is_color_without_sequence(front: Front) -> bool {
    let emoji = front.picture;
    let takes_none = front.last.is_some_and(|last| !takes_color(last));
    takes_none
        && (emoji.ends_with(KEYCAP)
            || front.ends_with_flag
            || emoji.ends_with(is_tag)
            || emoji.chars().next_back().is_some_and(is_pictograph))
}

/// The tag characters of a tag sequence, with the cancel tag that ends one. England, Scotland and
/// Wales are tag sequences too.
fn is_tag(character: char) -> bool {
    matches!(character, '\u{e0001}' | '\u{e0020}'..='\u{e007f}')
}

/// Whether a character is a regional indicator, one of the two letters of a flag.
fn is_regional_indicator(character: char) -> bool {
    matches!(character, '\u{1f1e6}'..='\u{1f1ff}')
}

/// The pictures that take a color of skin, as Unicode lists them.
fn takes_color(picture: char) -> bool {
    CodePointSetData::new::<EmojiModifierBase>().contains(picture)
}

/// Unlike the property `Emoji`, this one does not have the digits.
fn is_pictograph(character: char) -> bool {
    CodePointSetData::new::<ExtendedPictographic>().contains(character)
}

/// Whether a pictograph is text, which takes the sign for the emoji style. Behind any other
/// picture, the sign changes nothing, so it gets a mark.
fn is_text(pictograph: char) -> bool {
    !CodePointSetData::new::<EmojiPresentation>().contains(pictograph)
}
