use super::{BOTH, shown, shown_in};
use crate::visible::{Layout, Purpose};

#[test]
fn only_a_line_feed_breaks_a_line() {
    for purpose in BOTH {
        assert_eq!(shown("one\n\ntwo\n", purpose), "one\n\ntwo\n");
        assert_eq!(shown("one\r\ntwo\n", purpose), "one⟨U+000D⟩\ntwo\n");
        for other in ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'] {
            let marked = format!("one⟨U+{:04X}⟩two", u32::from(other));
            assert_eq!(shown(&format!("one{other}two"), purpose), marked);
        }
    }
}

#[test]
fn empty_lines_and_rows_of_blanks_stay() {
    let text = "\n\n\none\n\n\n\n    two        three    \n\t\t\n";
    for purpose in BOTH {
        assert_eq!(shown(text, purpose), text);
    }
}

#[test]
fn a_line_break_in_one_line_is_hidden() {
    for (text, marked) in [
        ("one\n\ntwo", "one⟨U+000A × 2⟩two"),
        ("one\r\ntwo", "one⟨U+000D⟩⟨U+000A⟩two"),
        ("one\u{2028}two", "one⟨U+2028⟩two"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown_in(Layout::OneLine, text, purpose), marked);
        }
    }
}

#[test]
fn the_line_ends_of_windows_stay_only_for_reading() {
    let text = "one\r\n\r\ntwo\u{c}\r\nthree";
    let marked = "one\r\n\r\ntwo⟨U+000C⟩\r\nthree";
    assert_eq!(shown(text, Purpose::Reading), marked);
    assert_eq!(shown("one\r\n", Purpose::Allowing), "one⟨U+000D⟩\n");
}

#[test]
fn one_other_line_end_makes_every_carriage_return_hidden() {
    for (text, marked) in [
        ("one\r\ntwo\nthree\r\n", "one⟨U+000D⟩\ntwo\nthree⟨U+000D⟩\n"),
        ("one\r\r\ntwo\r\n", "one⟨U+000D × 2⟩\ntwo⟨U+000D⟩\n"),
        ("one\r\nt\rwo\r\n", "one⟨U+000D⟩\nt⟨U+000D⟩wo⟨U+000D⟩\n"),
        ("one\r\ntwo\r\n\r", "one⟨U+000D⟩\ntwo⟨U+000D⟩\n⟨U+000D⟩"),
    ] {
        for purpose in BOTH {
            assert_eq!(shown(text, purpose), marked);
        }
    }
}

#[test]
fn a_tab_in_one_line_gets_a_mark() {
    for purpose in BOTH {
        assert_eq!(shown_in(Layout::OneLine, "a\tb", purpose), "a⟨U+0009⟩b");
        assert_eq!(
            shown_in(Layout::OneLine, "\t\t x", purpose),
            "⟨U+0009 × 2⟩ x"
        );
    }
}

#[test]
fn a_tab_in_several_lines_stays() {
    for purpose in BOTH {
        assert_eq!(shown("\ta  b\n\t\tc\n", purpose), "\ta  b\n\t\tc\n");
    }
}
