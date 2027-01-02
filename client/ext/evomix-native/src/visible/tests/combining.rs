//! Marks that stay with the character in front of them: the voice marks of kana (item 5.2), and the
//! marks that a font covers or drops (item 13.7).

use super::{BOTH, Layout, pieces, shown};

/// The 36 marks that the full block covers in the measurements of macOS 26.5.2 (item 13.7).
const BEHIND_FULL_BLOCK: [char; 36] = [
    '\u{334}',
    '\u{335}',
    '\u{336}',
    '\u{337}',
    '\u{338}',
    '\u{a51}',
    '\u{e3a}',
    '\u{eb1}',
    '\u{eb4}',
    '\u{eb6}',
    '\u{ebb}',
    '\u{ebc}',
    '\u{ec8}',
    '\u{ec9}',
    '\u{eca}',
    '\u{ecb}',
    '\u{ecd}',
    '\u{f18}',
    '\u{f7e}',
    '\u{16af0}',
    '\u{16af1}',
    '\u{16af2}',
    '\u{16af3}',
    '\u{16af4}',
    '\u{1712}',
    '\u{1713}',
    '\u{1714}',
    '\u{1a5b}',
    '\u{1a60}',
    '\u{1a6b}',
    '\u{1a73}',
    '\u{1a74}',
    '\u{1a75}',
    '\u{1a7f}',
    '\u{20dd}',
    '\u{20de}',
];

#[test]
fn a_mark_that_a_font_covers_or_drops_stays() {
    let measured: [(char, &[char]); 8] = [
        ('\u{2588}', &BEHIND_FULL_BLOCK),
        (
            '\u{f8ff}',
            &[
                '\u{16af0}',
                '\u{16af1}',
                '\u{16af2}',
                '\u{16af3}',
                '\u{16af4}',
            ],
        ),
        ('\u{a698}', &['\u{16af0}', '\u{16af2}']),
        ('\u{11083}', &['\u{110b1}']),
        ('\u{2014}', &['\u{335}', '\u{16af3}']),
        ('\u{750}', &['\u{335}']),
        ('\u{7ca}', &['\u{5c2}']),
        ('+', &['\u{16af3}']),
    ];
    for (base, marks) in measured {
        for mark in marks {
            let text = format!("{base}{mark}");
            for purpose in BOTH {
                assert_eq!(shown(&text, purpose), text);
            }
        }
    }
}

#[test]
fn a_mark_that_menlo_drops_after_a_letter_spelled_with_a_mark_stays() {
    // Menlo drops these, and the normal font of macOS shows them (item 13.7).
    for spelling in ['\u{342}', '\u{345}'] {
        for mark in '\u{300}'..='\u{343}' {
            let text = format!("\u{1f00}{spelling}{mark}");
            for purpose in BOTH {
                assert_eq!(shown(&text, purpose), text);
            }
        }
    }
}

#[test]
fn a_voice_mark_that_makes_one_of_five_letters_gets_a_mark_for_both_purposes() {
    // On a Mac with Korean in front of Japanese and Chinese, these five lose their mark, so it gets
    // a mark on every Mac (item 5.2).
    for (text, marked) in [
        ("\u{3046}\u{3099}", "\u{3046}⟨U+3099⟩"),
        ("\u{30ef}\u{3099}", "\u{30ef}⟨U+3099⟩"),
        ("\u{30f0}\u{3099}", "\u{30f0}⟨U+3099⟩"),
        ("\u{30f1}\u{3099}", "\u{30f1}⟨U+3099⟩"),
        ("\u{30f2}\u{3099}", "\u{30f2}⟨U+3099⟩"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn the_one_character_spellings_of_five_letters_stay() {
    // These show their own mark in every language (item 5.2).
    for text in ["\u{3094}", "\u{30f7}", "\u{30f8}", "\u{30f9}", "\u{30fa}"] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), text);
        }
    }
}

#[test]
fn a_long_run_of_colors_gets_a_mark_for_each() {
    // Each color differs from the one before it, so each one is read as a mark of its own.
    let run = "🏽🏿".repeat(10_000);
    for text in [format!("🏂{run}"), format!("🇫🇷{run}")] {
        for purpose in BOTH {
            assert_eq!(pieces(&text, purpose, Layout::SeveralLines).len(), 20_001);
        }
    }
}
