// Copyright © 2025 and 2026 Unicode®, Inc.
// For terms of use and license, see https://www.unicode.org/terms_of_use.html (SPDX: Unicode-3.0).
// Modified: transcribed into these tables from Unicode's emoji-sequences, emoji-zwj-sequences and
// emoji-variation-sequences files, versions 17.0 and 18.0. JOINED also has 511 sequences that none
// of these files or emoji-test lists. WITHOUT_COLOR and WRESTLERS come from measurements of macOS,
// not from Unicode: they mark 35 sequences that Unicode lists with a color. The measurements of
// macOS 14.0 used the text engine of macOS 26.5.2.
//! What belongs to an emoji, although nobody sees it by itself.

use icu_properties::CodePointSetData;
use icu_properties::props::{EmojiModifierBase, EmojiPresentation, ExtendedPictographic};

use super::flags::{is_listed_flag, is_regional_indicator};

pub(super) const JOINER: char = '\u{200d}';
const EMOJI_STYLE: char = '\u{fe0f}';
const KEYCAP: &str = "\u{fe0f}\u{20e3}";
/// England, Scotland and Wales. Any other text behind a black flag would be invisible.
const FLAGS: [&str; 3] = [
    "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
    "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
    "🏴\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}",
];

/// Unicode lists these with the sign for the emoji style, although they are emoji without it, too.
/// The emoji panel of macOS puts it behind some of them.
pub(super) const WITH_STYLE: &str = "\
    ⌚⌛⏩⏪⏫⏬⏰⏳◽◾☔☕♈♉♊♋♌♍♎♏♐♑♒♓♿⚓⚡⚪⚫⚽⚾⛄⛅⛎⛔⛪⛲⛳\
    ⛵⛺⛽✅✊✋✨❌❎❓❔❕❗➕➖➗➰➿⬛⬜⭐⭕🀄🈚🈯🌍🌎🌏🌕🌜🍸🎓🎧🎬🎭🎮🏂🏄\
    🏆🏊🏠🏭🐈🐕🐟🐦👂👆👇👈👉👍👎👓👪👽💣💰💳💻💿📋📚📟📤📥📦📪📫📬📭📷📹📺📻🔈\
    🔍🔒🔓🕐🕑🕒🕓🕔🕕🕖🕗🕘🕙🕚🕛🕜🕝🕞🕟🕠🕡🕢🕣🕤🕥🕦🕧😐🚇🚍🚑🚔🚘🚭🚲🚹🚺🚼";

/// A color of skin changes nothing in them, in macOS 14.0 or in a later version.
const WITHOUT_COLOR: [char; 5] = ['🏂', '👪', '👯', '🛌', '🧟'];
/// The same is true for these, but only in front of a sign for women or men.
const WRESTLERS: char = '🤼';
const SIGNS: [&str; 2] = ["\u{200d}♀\u{fe0f}", "\u{200d}♂\u{fe0f}"];
const CAN_HAVE_COLOR: char = '🏽';
pub(super) const HAS_COLOR: char = '🏿';
/// All that macOS draws as one picture when joiners stand between the places, on 14.0 and on
/// 26.5.2. Seven families with a color on the child (35 sequences) are left out: 26.5.2 draws them
/// as one picture, but 14.0 was not measured for them, so their joiners get marks. Between other
/// pictures, a joiner is invisible. At the end of a place, one sign says that a color of skin can
/// follow, and the other that it has to.
pub(super) const JOINED: &str = "
    ⛹🏃🏄🏊🏋🏌👮👰👱👳👷💁💂💆💇🕵🙅🙆🙇🙋🙍🙎🚣🚴🏽+♀♂
    🚵🚶🤦🤵🤷🤸🤹🤽🤾🦸🦹🧍🧎🧏🧔🧖🧗🧘🧙🧚🧛🧜🧝🏽+♀♂ 👯🤼🧞🧟+♀♂
    👨👩🧑🏽+⚕⚖✈🌾🍳🍼🎓🎤🎨🏫🏭💻💼🔧🔬🚀🚒🦯🦰🦱🦲🦳🦼🦽 🧑🏽+🎄
    👨👩🧑🏽+❤+👨👩🧑🏽 👨👩🧑🏽+❤+💋+👨👩🧑🏽 🫱🏽+🫲🏽
    👨+🤝+👨 👩+🤝+👨👩 🧑+🤝+🧑 👨👩🏿+🤝+👨👩🏿 🧑🏿+🤝+🧑🏿
    👨👩+👦👧 👨👩+👦+👦 👨👩+👧+👦👧
    👨+👨👩+👦👧 👨+👨👩+👦+👦 👨+👨👩+👧+👦👧 👩+👩+👦👧 👩+👩+👦+👦 👩+👩+👧+👦👧
    🏳+⚧🌈 🏴+☠ ❤+🔥🩹 🐈🐦+⬛ 🐕+🦺 🐻+❄ 👁+🗨 😮+💨 😵+💫 😶+🌫
";

/// How many bytes at the start are one emoji, with its parts.
pub(super) fn leading_emoji(text: &str) -> usize {
    let key = text.strip_prefix(|first| matches!(first, '0'..='9' | '#' | '*'));
    if key.is_some_and(|rest| rest.starts_with(KEYCAP)) {
        return 1 + KEYCAP.len();
    }
    if let Some(flag) = FLAGS.iter().find(|flag| text.starts_with(**flag)) {
        return flag.len();
    }
    let length = leading_picture(text);
    if !text[length..].starts_with(JOINER) {
        return length;
    }
    let joined = JOINED.split_whitespace();
    let lengths = joined.filter_map(|places| leading_joined(text, places));
    lengths.fold(length, usize::max)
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
            EMOJI_STYLE => takes_style(first) && !after.starts_with(is_color),
            color => is_color(color) && takes_color(first) && !is_lost_color(front, color, after),
        }
    });
    picture.len() + second.map_or(0, char::len_utf8)
}

/// The same for pictures that fit in these places.
fn leading_joined(text: &str, places: &str) -> Option<usize> {
    let mut rest = text;
    for (index, place) in places.split('+').enumerate() {
        if index > 0 {
            rest = rest.strip_prefix(JOINER)?;
        }
        let (picture, after) = rest.split_at(leading_picture(rest));
        let first = picture.chars().next()?;
        let fits = if picture.ends_with(is_color) {
            place.ends_with([CAN_HAVE_COLOR, HAS_COLOR])
        } else {
            let is_spelled_out = picture.ends_with(EMOJI_STYLE) == is_text(first);
            is_spelled_out && !place.ends_with(HAS_COLOR)
        };
        if !(place.contains(first) && fits) {
            return None;
        }
        rest = after;
    }
    Some(text.len() - rest.len())
}

/// The text in front of a position, without the links at its end.
#[derive(Clone, Copy)]
pub(super) struct Front<'text> {
    picture: &'text str,
    /// The last character, links included.
    last: Option<char>,
    /// Whether the picture ends with a flag that Unicode lists.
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
    /// The regional indicator that waits for a partner, when the run of indicators has an odd length.
    unpaired: Option<char>,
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
            self.unpaired = None;
            return;
        }
        self.end = end;
        self.ends_with_flag = false;
        if !is_regional_indicator(character) {
            self.unpaired = None;
        } else if let Some(first) = self.unpaired.take() {
            self.ends_with_flag = is_listed_flag(first, character);
        } else {
            self.unpaired = Some(character);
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

/// A color behind an emoji that takes none, such as a heart, or behind a flag that Unicode lists, has
/// no sequence in Unicode (item 4.3).
fn is_color_without_sequence(front: Front) -> bool {
    let emoji = front.picture;
    let takes_none = front.last.is_some_and(|last| !takes_color(last));
    takes_none
        && (emoji.ends_with(KEYCAP)
            || FLAGS.into_iter().any(|flag| emoji.ends_with(flag))
            || front.ends_with_flag
            || emoji.chars().next_back().is_some_and(is_pictograph))
}

/// The pictures that take a color of skin, as Unicode lists them.
fn takes_color(picture: char) -> bool {
    CodePointSetData::new::<EmojiModifierBase>().contains(picture)
}

/// Unlike the property `Emoji`, this one does not have the digits.
fn is_pictograph(character: char) -> bool {
    CodePointSetData::new::<ExtendedPictographic>().contains(character)
}

/// Whether a picture takes the sign for the emoji style. Behind any other picture, the sign changes
/// nothing, so it gets a mark.
fn takes_style(pictograph: char) -> bool {
    is_text(pictograph) || WITH_STYLE.contains(pictograph)
}

/// Whether a pictograph is text without the sign for the emoji style.
pub(super) fn is_text(pictograph: char) -> bool {
    !CodePointSetData::new::<EmojiPresentation>().contains(pictograph)
}
