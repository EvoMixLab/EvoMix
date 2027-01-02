use super::{BOTH, Purpose, shown};
use crate::visible::emoji::{HAS_COLOR, JOINED, WITH_STYLE, is_text};
use crate::visible::flags::LISTED;

const ENGLAND: &str = "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
const SCOTLAND: &str = "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
const WALES: &str = "🏴\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}";

#[test]
fn the_parts_of_an_emoji_stay() {
    for text in [
        "❤\u{fe0f} 🛠\u{fe0f} 👋🏽",
        "🇩🇪 🇨🇶 🇽🇽 🇩",
        ENGLAND,
        SCOTLAND,
        WALES,
        "🏴\u{200d}☠\u{fe0f}",
        "❤\u{fe0f}\u{200d}🔥",
        "🏳\u{fe0f}\u{200d}🌈",
        "👨\u{200d}👩\u{200d}👧\u{200d}👦",
        "👩🏽\u{200d}🚀",
        "🕵\u{fe0f}\u{200d}♂\u{fe0f}",
        "🕵🏽\u{200d}♂\u{fe0f}",
        "👩🏽\u{200d}❤\u{fe0f}\u{200d}💋\u{200d}👨🏿",
        "🧑\u{200d}🤝\u{200d}🧑",
        "👨🏻\u{200d}🤝\u{200d}👩🏿",
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), text);
        }
    }
    for key in "0123456789#*".chars() {
        // Everybody sees the key without U+FE0F, too.
        for keycap in [format!("{key}\u{fe0f}\u{20e3}"), format!("{key}\u{20e3}")] {
            for purpose in BOTH {
                assert_eq!(shown(&keycap, purpose), keycap);
            }
        }
    }
}

#[test]
fn the_emoji_style_stays_where_unicode_lists_it() {
    // `emoji-variation-sequences.txt` of 17.0 and 18.0 has so many that are emoji without it, too.
    assert_eq!(WITH_STYLE.chars().count(), 152);
    let panel_of_macos = "⌚⌛⏩⏪⏫⏬◽◾☔☕♈♉♊♋♌♍♎♏♐♑♒♓♿⚓⚡⚪⚫⚽⚾⛄⛅⛔⛪⛲⛳⛵⛺⛽✨❗⬛⬜⭐⭕🀄🈚🈯";
    for picture in WITH_STYLE.chars().chain(panel_of_macos.chars()) {
        for purpose in BOTH {
            let styled = format!("{picture}\u{fe0f}");
            assert_eq!(shown(&styled, purpose), styled);
        }
    }
}

#[test]
fn an_emoji_in_an_unusual_spelling_gets_marks() {
    for (text, marked) in [
        ("🌈\u{fe0f}", "🌈⟨U+FE0F⟩"),
        ("⭐\u{fe0f}\u{fe0f}", "⭐\u{fe0f}⟨U+FE0F⟩"),
        ("👍\u{fe0f}🏿", "👍⟨U+FE0F⟩⟨U+1F3FF⟩"),
        ("☎\u{fe0e} ⌚\u{fe0e}", "☎⟨U+FE0E⟩ ⌚⟨U+FE0E⟩"),
        ("✌\u{fe0f}🏿", "✌⟨U+FE0F⟩⟨U+1F3FF⟩"),
        ("\u{1fffd}\u{fe0f}", "⟨U+1FFFD⟩⟨U+FE0F⟩"),
        ("👩\u{200d}🚀\u{fe0f}", "👩\u{200d}🚀⟨U+FE0F⟩"),
        ("🏃\u{200d}♀", "🏃⟨U+200D⟩♀"),
        ("🏳\u{200d}🌈", "🏳⟨U+200D⟩🌈"),
        ("🐈\u{200d}⬛\u{fe0f}", "🐈⟨U+200D⟩⬛\u{fe0f}"),
        ("🐈\u{fe0f}\u{200d}⬛", "🐈\u{fe0f}⟨U+200D⟩⬛"),
        ("🕵🏽\u{fe0f}\u{200d}♂\u{fe0f}", "🕵🏽⟨U+FE0F⟩⟨U+200D⟩♂\u{fe0f}"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_color_of_skin_that_changes_nothing_is_hidden() {
    for (text, marked) in [
        ("🏂🏿 👪🏻 🛌🏼", "🏂⟨U+1F3FF⟩ 👪⟨U+1F3FB⟩ 🛌⟨U+1F3FC⟩"),
        ("👯🏽 🧟🏾", "👯⟨U+1F3FD⟩ 🧟⟨U+1F3FE⟩"),
        ("👯🏻\u{200d}♂\u{fe0f}", "👯⟨U+1F3FB⟩⟨U+200D⟩♂\u{fe0f}"),
        ("🧟🏿\u{200d}♀\u{fe0f}", "🧟⟨U+1F3FF⟩⟨U+200D⟩♀\u{fe0f}"),
        // Wrestlers lose their color only as women or men.
        ("🤼🏻\u{200d}♀\u{fe0f}", "🤼⟨U+1F3FB⟩⟨U+200D⟩♀\u{fe0f}"),
        ("🤼🏿\u{200d}♂\u{fe0f}", "🤼⟨U+1F3FF⟩⟨U+200D⟩♂\u{fe0f}"),
        ("🤼🏻 🤼🏻\u{200d}🔥", "🤼🏻 🤼🏻⟨U+200D⟩🔥"),
        (
            "🤼🏻\u{200d}♀ a🏻\u{200d}♀\u{fe0f}",
            "🤼🏻⟨U+200D⟩♀ a🏻⟨U+200D⟩♀\u{fe0f}",
        ),
        ("🧟\u{200d}♀\u{fe0f}", "🧟\u{200d}♀\u{fe0f}"),
        ("🏄🏿 🏂 🏿 🏂🏿🏿", "🏄🏿 🏂 🏿 🏂⟨U+1F3FF × 2⟩"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_joiner_between_separate_pictures_is_hidden() {
    for (text, marked) in [
        ("📁\u{200d}🔥", "📁⟨U+200D⟩🔥"),
        // A family has children, and one that has colors of skin is drawn person by person.
        ("👨\u{200d}👩 👩\u{200d}👨", "👨⟨U+200D⟩👩 👩⟨U+200D⟩👨"),
        ("👨🏽\u{200d}👩\u{200d}👦", "👨🏽⟨U+200D⟩👩\u{200d}👦"),
        ("👩\u{200d}👦\u{200d}👧", "👩\u{200d}👦⟨U+200D⟩👧"),
        ("🧞🏽\u{200d}♀\u{fe0f}", "🧞⟨U+1F3FD⟩⟨U+200D⟩♀\u{fe0f}"),
        ("👨🏽\u{200d}🤝\u{200d}👨", "👨🏽⟨U+200D⟩🤝⟨U+200D⟩👨"),
        ("👩\u{200d}\u{200d}🚀", "👩⟨U+200D × 2⟩🚀"),
        // Newer versions of macOS draw these as one picture, but macOS 14.0 does not.
        ("🙂\u{200d}↔\u{fe0f}", "🙂⟨U+200D⟩↔\u{fe0f}"),
        ("🐦\u{200d}🔥 🐦\u{200d}⬛", "🐦⟨U+200D⟩🔥 🐦\u{200d}⬛"),
        (
            "🏃\u{200d}♀\u{fe0f}\u{200d}➡\u{fe0f}",
            "🏃\u{200d}♀\u{fe0f}⟨U+200D⟩➡\u{fe0f}",
        ),
        ("🧑🏻\u{200d}🐰\u{200d}🧑🏿", "🧑🏻⟨U+200D⟩🐰⟨U+200D⟩🧑🏿"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_color_of_skin_after_an_emoji_that_takes_none_gets_a_mark() {
    for (text, marked) in [
        ("❤🏽", "❤⟨U+1F3FD⟩"),
        ("😀🏽 🌈🏿", "😀⟨U+1F3FD⟩ 🌈⟨U+1F3FF⟩"),
        ("📁🏽", "📁⟨U+1F3FD⟩"),
        ("🧞🏽", "🧞⟨U+1F3FD⟩"),
        // A sheaf of rice takes no color, so the color beside it gets a mark of its own.
        ("👩\u{200d}🌾🏽", "👩\u{200d}🌾⟨U+1F3FD⟩"),
        ("👍\u{fe0f}🏽", "👍⟨U+FE0F⟩⟨U+1F3FD⟩"),
        ("🏂\u{fe0e}🏽", "🏂⟨U+FE0E⟩⟨U+1F3FD⟩"),
        ("1\u{fe0f}\u{20e3}🏽", "1\u{fe0f}\u{20e3}⟨U+1F3FD⟩"),
        // A color behind a joiner belongs to the emoji before the joiner.
        ("🏂\u{200d}🏿", "🏂⟨U+200D⟩⟨U+1F3FF⟩"),
        ("👩\u{200d}🏽", "👩⟨U+200D⟩⟨U+1F3FD⟩"),
        // Only the first color after an emoji that takes colors stays.
        ("🏄🏽🏿", "🏄🏽⟨U+1F3FF⟩"),
        ("❤🏽🏽", "❤⟨U+1F3FD × 2⟩"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_color_of_skin_beside_a_letter_or_a_digit_stays() {
    for text in ["a🏽 1🏽", "🇩🏽 🏽", "🏂 🏿", "1🏽"] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), text);
        }
    }
}

#[test]
fn every_row_of_the_table_is_one_emoji() {
    let colors = ['🏻', '🏼', '🏽', '🏾', '🏿'];
    let mut count = 0;
    for places in JOINED.split_whitespace() {
        let mut texts = vec![String::new()];
        for place in places.split('+') {
            let pictures = place.trim_end_matches(colors);
            let mut parts = Vec::new();
            for picture in pictures.chars() {
                if !place.ends_with(HAS_COLOR) {
                    let style = if is_text(picture) { "\u{fe0f}" } else { "" };
                    parts.push(format!("{picture}{style}"));
                }
                if pictures != place {
                    parts.extend(colors.map(|color| format!("{picture}{color}")));
                }
            }
            let joiner = if texts == [""] { "" } else { "\u{200d}" };
            let longer = |text: &String| {
                let next = parts.iter().map(|part| format!("{text}{joiner}{part}"));
                next.collect::<Vec<_>>()
            };
            texts = texts.iter().flat_map(longer).collect();
        }
        for text in &texts {
            assert_eq!(&shown(text, Purpose::Allowing), text);
        }
        count += texts.len();
    }
    // So many were drawn, in the fonts of macOS 14.0 and 26.5.2.
    assert_eq!(count, 1_861);
}

#[test]
fn a_color_of_skin_after_a_listed_flag_gets_a_mark() {
    for (text, marked) in [
        ("🇫🇷🏽", "🇫🇷⟨U+1F3FD⟩"),
        ("🇫🇷🏽🏽", "🇫🇷⟨U+1F3FD × 2⟩"),
        // Pairs are counted from the start of a run of regional indicators.
        ("🇺🇸🇫🇷🏽", "🇺🇸🇫🇷⟨U+1F3FD⟩"),
        ("🇫🇷\u{fe0f}🏽", "🇫🇷⟨U+FE0F⟩⟨U+1F3FD⟩"),
        // A pair that Unicode does not list stays, and so does a lone regional indicator.
        ("🇽🇽🏽", "🇽🇽🏽"),
        ("🇽🇫🇷🏽", "🇽🇫🇷🏽"),
        // A link between two regional indicators keeps them apart.
        ("🇫\u{fe0f}🇷🏽", "🇫⟨U+FE0F⟩🇷🏽"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_color_of_skin_after_any_listed_flag_gets_a_mark() {
    for [first, second] in LISTED {
        let flag: String = [first, second]
            .into_iter()
            .filter_map(|letter| char::from_u32(0x1f1e6 + u32::from(letter - b'A')))
            .collect();
        let marked = format!("{flag}⟨U+1F3FD⟩");
        for purpose in BOTH {
            assert_eq!(shown(&format!("{flag}🏽"), purpose), marked);
        }
    }
}

#[test]
fn links_and_tags_that_are_not_part_of_an_emoji_are_marked() {
    for (text, marked) in [
        ("1\u{fe0f} = 2", "1⟨U+FE0F⟩ = 2".to_owned()),
        ("a\u{fe0f}\u{20e3}", "a⟨U+FE0F⟩⟨U+20E3⟩".to_owned()),
        ("❤\u{fe0f}\u{fe0f}", "❤\u{fe0f}⟨U+FE0F⟩".to_owned()),
        ("👩\u{200d} rm", "👩⟨U+200D⟩ rm".to_owned()),
        ("a\u{200d}👩", "a⟨U+200D⟩👩".to_owned()),
        ("a\u{fe0f}\u{200d}👩", "a⟨U+FE0F⟩⟨U+200D⟩👩".to_owned()),
        (
            "🏴\u{e0072}\u{e006d}\u{e007f}",
            "🏴⟨U+E0072⟩⟨U+E006D⟩⟨U+E007F⟩".to_owned(),
        ),
        (
            &format!("{ENGLAND}\u{e0072}\u{e006d}"),
            format!("{ENGLAND}⟨U+E0072⟩⟨U+E006D⟩"),
        ),
        (
            &format!("👩\u{200d}{ENGLAND}\u{200d}👩"),
            format!("👩⟨U+200D⟩{ENGLAND}⟨U+200D⟩👩"),
        ),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}
