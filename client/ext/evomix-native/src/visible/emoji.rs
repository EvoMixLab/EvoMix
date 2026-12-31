//! What belongs to an emoji, although nobody sees it by itself.

use icu_properties::CodePointSetData;
use icu_properties::props::{EmojiModifierBase, EmojiPresentation, ExtendedPictographic};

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
/// All that macOS draws as one picture when joiners stand between the places, if macOS 14.0 has it,
/// too. Between other pictures, a joiner is invisible. At the end of a place, one sign says that a
/// color of skin can follow, and the other that it has to.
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

/// How many bytes at the start are one emoji in the spelling that Unicode recommends.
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
        match *second {
            EMOJI_STYLE => takes_style(first) && !after.starts_with(is_color),
            color => is_color(color) && takes_color(first) && !is_lost_color(picture, color, after),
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

/// Whether a color of skin shows nothing between these parts of a text.
pub(super) fn is_lost_color(before: &str, color: char, after: &str) -> bool {
    is_color(color)
        && (before.ends_with(WITHOUT_COLOR)
            || before.ends_with(WRESTLERS) && SIGNS.iter().any(|sign| after.starts_with(sign)))
}

fn is_color(character: char) -> bool {
    matches!(character, '🏻'..='🏿')
}

/// Behind any other picture, a color of skin is a square of its own, or it shows nothing.
fn takes_color(picture: char) -> bool {
    CodePointSetData::new::<EmojiModifierBase>().contains(picture)
}

/// Unlike the property `Emoji`, this one does not have the digits.
fn is_pictograph(character: char) -> bool {
    CodePointSetData::new::<ExtendedPictographic>().contains(character)
}

/// Behind any other picture, nobody sees the sign for the emoji style, and nobody needs it.
fn takes_style(pictograph: char) -> bool {
    is_text(pictograph) || WITH_STYLE.contains(pictograph)
}

/// Whether a pictograph is text without the sign for the emoji style.
pub(super) fn is_text(pictograph: char) -> bool {
    !CodePointSetData::new::<EmojiPresentation>().contains(pictograph)
}
