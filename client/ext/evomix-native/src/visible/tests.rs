mod emoji;
mod lines;

use super::*;

const BOTH: [Purpose; 2] = [Purpose::Reading, Purpose::Allowing];

/// The pieces of several lines, in the short way in which these tests write them.
fn shown(text: &str, purpose: Purpose) -> String {
    shown_in(Layout::SeveralLines, text, purpose)
}

fn shown_in(layout: Layout, text: &str, purpose: Purpose) -> String {
    let short = |piece: &Piece| match *piece {
        Piece::Seen(text) => text.to_owned(),
        Piece::Hidden { character, count } => {
            let times = if count > 1 {
                format!(" × {count}")
            } else {
                String::new()
            };
            format!("⟨U+{:04X}{times}⟩", u32::from(character))
        }
    };
    pieces(text, purpose, layout).iter().map(short).collect()
}

#[test]
fn what_cannot_be_seen_shows_as_a_mark() {
    for (text, marked) in [
        ("if (admin\u{202e}) {", "if (admin⟨U+202E⟩) {"),
        ("a\u{200b}b", "a⟨U+200B⟩b"),
        ("\u{feff}#!/bin/sh", "⟨U+FEFF⟩#!/bin/sh"),
        ("\u{1b}[31mred", "⟨U+001B⟩[31mred"),
        ("rm\u{a0}-rf", "rm⟨U+00A0⟩-rf"),
        ("변수\u{3164}", "변수⟨U+3164⟩"),
        ("one\rtwo", "one⟨U+000D⟩two"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn what_can_be_seen_stays() {
    for text in [
        "let sum = 1;",
        "naïve — Ελλάδα 🦀 ⟨U+202E⟩",
        "1\u{20e3} e\u{301} 🏽 a🏽 📁🏽",
        // Signs that enclose or cover the digits behind them, although Unicode calls them formats.
        "\u{600}12 \u{605}12 \u{6dd}12 \u{70f}\u{710} \u{890}1 \u{891}1 \u{8e2}12 \u{110bd} \u{110cd}",
        // The logo of Apple, although it is a private character.
        "\u{f8ff}",
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), text);
            assert_eq!(shown_in(Layout::OneLine, text, purpose), text);
            assert!(pieces("", purpose, Layout::OneLine).is_empty());
        }
    }
}

#[test]
fn every_kind_of_hidden_character_counts() {
    let hidden = "\u{0}\u{9f}\u{ad}\u{34f}\u{378}\u{61c}\u{115f}\u{17b5}\u{180f}\u{2003}\u{2028}\
        \u{2029}\u{2064}\u{206f}\u{2800}\u{ffa0}\u{fff0}\u{13430}\u{1bca0}\u{1d173}\u{e0080}\
        \u{e01ef}\u{e0fff}";
    let private = "\u{e000}\u{e0b0}\u{f850}\u{f8fe}\u{100202}";
    let kept_for_emoji = "\u{1f02c}\u{1fffd}";
    for character in [hidden, private, kept_for_emoji].concat().chars() {
        let text = format!("a{character}b");
        let mark = Piece::Hidden {
            character,
            count: 1,
        };
        for purpose in BOTH {
            let expected = [Piece::Seen("a"), mark, Piece::Seen("b")];
            assert_eq!(pieces(&text, purpose, Layout::SeveralLines), expected);
        }
    }
}

#[test]
fn what_fonts_draw_as_nothing_counts_too() {
    let empty = "\u{181a}\u{fa2e}\u{fa2f}\u{fffc}\u{ffff}\u{13441}\u{13442}\u{11d45}\u{11d97}\
        \u{16fe4}\u{1d159}";
    for character in empty.chars() {
        let mark = Piece::Hidden {
            character,
            count: 1,
        };
        for purpose in BOTH {
            let (alone, behind) = (character.to_string(), format!("a{character}"));
            assert_eq!(pieces(&alone, purpose, Layout::OneLine), [mark]);
            let expected = [Piece::Seen("a"), mark];
            assert_eq!(pieces(&behind, purpose, Layout::OneLine), expected);
        }
    }
}

#[test]
fn equal_ones_in_a_row_share_a_mark() {
    for (text, marked) in [
        (
            "a\u{200b}\u{200b}\u{200b}\u{200c}b",
            "a⟨U+200B × 3⟩⟨U+200C⟩b",
        ),
        ("\u{200b}a\u{200b}", "⟨U+200B⟩a⟨U+200B⟩"),
        ("x\u{3000}\u{3000}= 1", "x⟨U+3000 × 2⟩= 1"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
    let many = "\u{200b}".repeat(3_000);
    assert_eq!(shown(&many, Purpose::Reading), "⟨U+200B × 3000⟩");
}

#[test]
fn what_words_need_stays_only_for_reading() {
    for (text, marked) in [
        ("می\u{200c}خواهم", "می⟨U+200C⟩خواهم"),
        ("क्\u{200d}ष", "क्⟨U+200D⟩ष"),
        ("ක්\u{200d}ය", "ක්⟨U+200D⟩ය"),
        ("\u{5909}\u{3000}x", "\u{5909}⟨U+3000⟩x"),
        ("\u{3000}\u{3000}\u{6bb5}", "⟨U+3000 × 2⟩\u{6bb5}"),
        ("변수\u{3000}x", "변수⟨U+3000⟩x"),
        ("\u{1100}\u{1161}\u{3000}x", "\u{1100}\u{1161}⟨U+3000⟩x"),
        ("ｱ\u{3000}x", "ｱ⟨U+3000⟩x"),
        ("ク\u{3099}\u{3000}x", "ク\u{3099}⟨U+3000⟩x"),
        ("ハ\u{309a}\u{3000}x", "ハ\u{309a}⟨U+3000⟩x"),
        ("\u{f900}\u{3000}x", "\u{f900}⟨U+3000⟩x"),
        ("\u{20000}\u{3000}x", "\u{20000}⟨U+3000⟩x"),
    ] {
        assert_eq!(shown(text, Purpose::Reading), text);
        assert_eq!(shown(text, Purpose::Allowing), marked);
    }
}

#[test]
fn a_wide_blank_stays_beside_chinese_japanese_and_korean() {
    // The first and the last character of each range.
    let inside = [
        ('\u{1100}', '\u{11ff}'),
        ('\u{2e80}', '\u{2fd5}'),
        ('\u{3001}', '\u{9fff}'),
        ('\u{a960}', '\u{a97c}'),
        ('\u{ac00}', '\u{d7fb}'),
        ('\u{f900}', '\u{fad9}'),
        ('\u{fe30}', '\u{fe4f}'),
        ('\u{ff01}', '\u{ffdc}'),
        ('\u{1b000}', '\u{1b2fb}'),
        ('\u{20000}', '\u{3fc3f}'),
    ];
    // Right outside of the ranges, and at the ends of ranges that nobody has filled yet.
    let outside = [
        ('\u{10ff}', '\u{1200}'),
        ('\u{2e7f}', '\u{2fdf}'),
        ('\u{2fe0}', '\u{a000}'),
        ('\u{a95f}', '\u{a97f}'),
        ('\u{a980}', '\u{abff}'),
        ('\u{d7ff}', '\u{e000}'),
        ('\u{f8ff}', '\u{faff}'),
        ('\u{fb00}', '\u{fe2f}'),
        ('\u{fe50}', '\u{ff00}'),
        ('\u{ffdd}', '\u{1afff}'),
        ('\u{1b2ff}', '\u{1b300}'),
        ('\u{1ffff}', '\u{3ffff}'),
        // The blank does not count itself.
        ('\u{40000}', '\u{3000}'),
    ];
    let stays = |text: &str| !shown(text, Purpose::Reading).contains("⟨U+3000");
    for (pairs, expected) in [(&inside[..], true), (&outside[..], false)] {
        for beside in pairs.iter().flat_map(|(first, last)| [first, last]) {
            let code = u32::from(*beside);
            assert_eq!(stays(&format!("x\u{3000}{beside}")), expected, "{code:X}");
            assert_eq!(stays(&format!("{beside}\u{3000}x")), expected, "{code:X}");
        }
    }
}

#[test]
fn what_no_word_needs_gets_a_mark() {
    for (text, marked) in [
        ("ab\u{200d}cd", "ab⟨U+200D⟩cd"),
        ("م\u{200c}\u{200c}م", "م⟨U+200C × 2⟩م"),
        ("م\u{200c} م", "م⟨U+200C⟩ م"),
        ("۱\u{200c}۲", "۱⟨U+200C⟩۲"),
        ("a\u{200c}م", "a⟨U+200C⟩م"),
        ("ก\u{200c}ก", "ก⟨U+200C⟩ก"),
        ("x\u{3000}= 1", "x⟨U+3000⟩= 1"),
        ("x\u{3164}\u{3000}= 1", "x⟨U+3164⟩⟨U+3000⟩= 1"),
        ("x\u{3099}\u{3000}= 1", "x⟨U+3099⟩⟨U+3000⟩= 1"),
        ("x\u{3000}\u{3164}", "x⟨U+3000⟩⟨U+3164⟩"),
        ("x\u{3000}\u{3099}", "x⟨U+3000⟩⟨U+3099⟩"),
        ("x\u{3000}\u{309a}", "x⟨U+3000⟩⟨U+309A⟩"),
        // The first one gets a mark, so there is nothing before the joiner.
        ("\u{94d}\u{200d}ष", "⟨U+094D⟩⟨U+200D⟩ष"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_voice_mark_stays_only_as_part_of_a_letter() {
    for (text, marked) in [
        ("か\u{3099}き\u{3099}", "か\u{3099}き\u{3099}"),
        ("ハ\u{309a}ウ\u{3099}", "ハ\u{309a}ウ\u{3099}"),
        ("ホ\u{309a}ヽ\u{3099}", "ホ\u{309a}ヽ\u{3099}"),
        ("こゝ\u{3099}", "こゝ\u{3099}"),
        ("う\u{3099}", "う⟨U+3099⟩"),
        ("ワ\u{3099}ヲ\u{3099}", "ワ⟨U+3099⟩ヲ⟨U+3099⟩"),
        ("변수\u{3099}", "변수⟨U+3099⟩"),
        ("a\u{309a}", "a⟨U+309A⟩"),
        ("か\u{309a}", "か⟨U+309A⟩"),
        ("か\u{3099}\u{3099}", "か⟨U+3099 × 2⟩"),
        ("う\u{3099}\u{3099}", "う⟨U+3099 × 2⟩"),
        ("は\u{3099}\u{309a}", "は⟨U+3099⟩⟨U+309A⟩"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_voice_mark_before_another_combining_mark_is_hidden() {
    for (text, marked) in [
        ("か\u{3099}\u{301}", "か⟨U+3099⟩⟨U+0301⟩"),
        (
            "ハ\u{309a}\u{20dd}\u{302}ハ",
            "ハ⟨U+309A⟩⟨U+20DD⟩⟨U+0302⟩ハ",
        ),
        ("か\u{3099}\u{fe0f}", "か⟨U+3099⟩⟨U+FE0F⟩"),
        ("か\u{3099}\u{3099}\u{301}", "か⟨U+3099 × 2⟩⟨U+0301⟩"),
        // The voice mark is the last one, or the letter is one character.
        ("か\u{3099}", "か\u{3099}"),
        ("か\u{3099}か\u{301}", "か\u{3099}か\u{301}"),
        ("\u{304c}\u{301}\u{3094}", "\u{304c}\u{301}\u{3094}"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_combining_mark_without_a_character_before_it_is_hidden() {
    for (text, marked) in [
        ("\u{301}a", "⟨U+0301⟩a"),
        ("a\n\u{301}\u{301}\u{302}b", "a\n⟨U+0301 × 2⟩⟨U+0302⟩b"),
        ("a\u{200b}\u{301}b\u{301}", "a⟨U+200B⟩⟨U+0301⟩b\u{301}"),
        ("🛠\u{fe0e}\u{20e3}", "🛠⟨U+FE0E⟩⟨U+20E3⟩"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn pieces_give_every_text_back() {
    let characters = "a1\n❤👩🏂🏽🏴\u{200b}\u{200d}\u{fe0f}\u{20e3}\u{3000}\u{5909}م\u{301}\u{e0067}";
    let mut texts = vec![String::new()];
    for _ in 0..4 {
        let longer = |text| characters.chars().map(move |next| format!("{text}{next}"));
        texts = texts.iter().flat_map(longer).collect();
    }
    let ways = [
        (Purpose::Reading, Layout::SeveralLines),
        (Purpose::Allowing, Layout::OneLine),
    ];
    for (text, (purpose, layout)) in texts.iter().flat_map(|text| ways.map(|way| (text, way))) {
        let pieces = pieces(text, purpose, layout);
        let original = pieces.iter().map(|piece| match piece {
            Piece::Seen(text) => (*text).to_owned(),
            Piece::Hidden { character, count } => character.to_string().repeat(*count),
        });
        assert_eq!(&original.collect::<String>(), text);
        for pair in pieces.windows(2) {
            let apart = match (pair[0], pair[1]) {
                (Piece::Seen(_), Piece::Seen(_)) => false,
                (
                    Piece::Hidden { character: one, .. },
                    Piece::Hidden {
                        character: other, ..
                    },
                ) => one != other,
                _ => true,
            };
            assert!(apart, "{text:?} as {pieces:?}");
        }
    }
}
