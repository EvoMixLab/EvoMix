use super::{BOTH, shown};

const ENGLAND: &str = "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
const SCOTLAND: &str = "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
const WALES: &str = "🏴\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}";
const ENGLAND_MARKED: &str = "🏴⟨U+E0067⟩⟨U+E0062⟩⟨U+E0065⟩⟨U+E006E⟩⟨U+E0067⟩⟨U+E007F⟩";

#[test]
fn the_parts_of_an_emoji_stay() {
    for text in ["❤\u{fe0f} 🛠\u{fe0f} 👋🏽", "🇩🇪 🇨🇶 🇽🇽 🇩"] {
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
fn a_joiner_or_tag_in_an_emoji_gets_a_mark() {
    // The tables of EvoMixLab/EvoMix#115 bring back the emoji without these marks.
    for (text, marked) in [
        (ENGLAND, ENGLAND_MARKED),
        (
            SCOTLAND,
            "🏴⟨U+E0067⟩⟨U+E0062⟩⟨U+E0073⟩⟨U+E0063⟩⟨U+E0074⟩⟨U+E007F⟩",
        ),
        (
            WALES,
            "🏴⟨U+E0067⟩⟨U+E0062⟩⟨U+E0077⟩⟨U+E006C⟩⟨U+E0073⟩⟨U+E007F⟩",
        ),
        ("🏴\u{200d}☠\u{fe0f}", "🏴⟨U+200D⟩☠\u{fe0f}"),
        ("❤\u{fe0f}\u{200d}🔥", "❤\u{fe0f}⟨U+200D⟩🔥"),
        ("🏳\u{fe0f}\u{200d}🌈", "🏳\u{fe0f}⟨U+200D⟩🌈"),
        (
            "👨\u{200d}👩\u{200d}👧\u{200d}👦",
            "👨⟨U+200D⟩👩⟨U+200D⟩👧⟨U+200D⟩👦",
        ),
        ("👩🏽\u{200d}🚀", "👩🏽⟨U+200D⟩🚀"),
        ("🕵\u{fe0f}\u{200d}♂\u{fe0f}", "🕵\u{fe0f}⟨U+200D⟩♂\u{fe0f}"),
        ("🕵🏽\u{200d}♂\u{fe0f}", "🕵🏽⟨U+200D⟩♂\u{fe0f}"),
        (
            "👩🏽\u{200d}❤\u{fe0f}\u{200d}💋\u{200d}👨🏿",
            "👩🏽⟨U+200D⟩❤\u{fe0f}⟨U+200D⟩💋⟨U+200D⟩👨🏿",
        ),
        ("🧑\u{200d}🤝\u{200d}🧑", "🧑⟨U+200D⟩🤝⟨U+200D⟩🧑"),
        ("👨🏻\u{200d}🤝\u{200d}👩🏿", "👨🏻⟨U+200D⟩🤝⟨U+200D⟩👩🏿"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn the_emoji_style_behind_an_emoji_without_it_gets_a_mark() {
    // The tables of EvoMixLab/EvoMix#115 bring back the sign behind the pictures that Unicode
    // lists with it.
    let panel_of_macos = "⌚⌛⏩⏪⏫⏬◽◾☔☕♈♉♊♋♌♍♎♏♐♑♒♓♿⚓⚡⚪⚫⚽⚾⛄⛅⛔⛪⛲⛳⛵⛺⛽✨❗⬛⬜⭐⭕🀄🈚🈯";
    for picture in panel_of_macos.chars() {
        let styled = format!("{picture}\u{fe0f}");
        for purpose in BOTH {
            assert_eq!(shown(&styled, purpose), format!("{picture}⟨U+FE0F⟩"));
        }
    }
}

#[test]
fn an_emoji_in_an_unusual_spelling_gets_marks() {
    // The tables of EvoMixLab/EvoMix#115 bring back the sign and the joiners of these emoji.
    for (text, marked) in [
        ("🌈\u{fe0f}", "🌈⟨U+FE0F⟩"),
        ("⭐\u{fe0f}\u{fe0f}", "⭐⟨U+FE0F × 2⟩"),
        ("👍\u{fe0f}🏿", "👍⟨U+FE0F⟩⟨U+1F3FF⟩"),
        ("☎\u{fe0e} ⌚\u{fe0e}", "☎⟨U+FE0E⟩ ⌚⟨U+FE0E⟩"),
        ("✌\u{fe0f}🏿", "✌⟨U+FE0F⟩⟨U+1F3FF⟩"),
        ("\u{1fffd}\u{fe0f}", "⟨U+1FFFD⟩⟨U+FE0F⟩"),
        ("👩\u{200d}🚀\u{fe0f}", "👩⟨U+200D⟩🚀⟨U+FE0F⟩"),
        ("🏃\u{200d}♀", "🏃⟨U+200D⟩♀"),
        ("🏳\u{200d}🌈", "🏳⟨U+200D⟩🌈"),
        ("🐈\u{200d}⬛\u{fe0f}", "🐈⟨U+200D⟩⬛⟨U+FE0F⟩"),
        ("🐈\u{fe0f}\u{200d}⬛", "🐈⟨U+FE0F⟩⟨U+200D⟩⬛"),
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
        // The tables of EvoMixLab/EvoMix#115 bring back the joiner-less sign here.
        ("🧟\u{200d}♀\u{fe0f}", "🧟⟨U+200D⟩♀\u{fe0f}"),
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
        ("👨\u{200d}👩 👩\u{200d}👨", "👨⟨U+200D⟩👩 👩⟨U+200D⟩👨"),
        // The tables of EvoMixLab/EvoMix#115 bring back the joiners of families and professions.
        ("👨🏽\u{200d}👩\u{200d}👦", "👨🏽⟨U+200D⟩👩⟨U+200D⟩👦"),
        ("👩\u{200d}👦\u{200d}👧", "👩⟨U+200D⟩👦⟨U+200D⟩👧"),
        ("🧞🏽\u{200d}♀\u{fe0f}", "🧞⟨U+1F3FD⟩⟨U+200D⟩♀\u{fe0f}"),
        ("👨🏽\u{200d}🤝\u{200d}👨", "👨🏽⟨U+200D⟩🤝⟨U+200D⟩👨"),
        ("👩\u{200d}\u{200d}🚀", "👩⟨U+200D × 2⟩🚀"),
        // Newer versions of macOS draw these as one picture, but macOS 14.0 does not.
        ("🙂\u{200d}↔\u{fe0f}", "🙂⟨U+200D⟩↔\u{fe0f}"),
        ("🐦\u{200d}🔥 🐦\u{200d}⬛", "🐦⟨U+200D⟩🔥 🐦⟨U+200D⟩⬛"),
        (
            "🏃\u{200d}♀\u{fe0f}\u{200d}➡\u{fe0f}",
            "🏃⟨U+200D⟩♀\u{fe0f}⟨U+200D⟩➡\u{fe0f}",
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
        // The tables of EvoMixLab/EvoMix#115 bring back the joiner-less spelling.
        ("👩\u{200d}🌾🏽", "👩⟨U+200D⟩🌾⟨U+1F3FD⟩"),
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
fn a_color_of_skin_after_a_pair_of_regional_indicators_gets_a_mark() {
    for (text, marked) in [
        ("🇫🇷🏽", "🇫🇷⟨U+1F3FD⟩"),
        ("🇫🇷🏽🏽", "🇫🇷⟨U+1F3FD × 2⟩"),
        // Pairs are counted from the start of a run of regional indicators.
        ("🇺🇸🇫🇷🏽", "🇺🇸🇫🇷⟨U+1F3FD⟩"),
        ("🇫🇷\u{fe0f}🏽", "🇫🇷⟨U+FE0F⟩⟨U+1F3FD⟩"),
        // The tables of EvoMixLab/EvoMix#115 bring back the pairs that Unicode does not list
        // as flags, and with them the color behind such a pair without a mark.
        ("🇽🇽🏽", "🇽🇽⟨U+1F3FD⟩"),
        // A lone regional indicator stays, with or without a pair in front of it.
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
fn a_color_of_skin_after_any_pair_of_regional_indicators_gets_a_mark() {
    // Until the tables of EvoMixLab/EvoMix#115 come, every pair counts as a flag.
    let letters: Vec<char> = ('\u{1f1e6}'..='\u{1f1ff}').collect();
    for first in &letters {
        for second in &letters {
            let flag = format!("{first}{second}");
            let marked = format!("{flag}⟨U+1F3FD⟩");
            for purpose in BOTH {
                assert_eq!(shown(&format!("{flag}🏽"), purpose), marked);
            }
        }
    }
}

#[test]
fn a_color_of_skin_after_a_tag_sequence_gets_a_mark() {
    // A tag sequence counts as a flag, as England does, so the color behind it gets a mark.
    for (text, marked) in [
        (format!("{ENGLAND}🏽"), format!("{ENGLAND_MARKED}⟨U+1F3FD⟩")),
        (
            "🏴\u{e0072}\u{e006d}\u{e007f}🏽".to_owned(),
            "🏴⟨U+E0072⟩⟨U+E006D⟩⟨U+E007F⟩⟨U+1F3FD⟩".to_owned(),
        ),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(&text, purpose), marked);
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
            format!("{ENGLAND_MARKED}⟨U+E0072⟩⟨U+E006D⟩"),
        ),
        (
            &format!("👩\u{200d}{ENGLAND}\u{200d}👩"),
            format!("👩⟨U+200D⟩{ENGLAND_MARKED}⟨U+200D⟩👩"),
        ),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(&text, purpose), marked);
        }
    }
}
