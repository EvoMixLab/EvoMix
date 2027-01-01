use fastrand::Rng;

use super::*;
use crate::terminal::made_up::{escape_codes, read, screen_with};

const LINE: &str = "────────────────────────────────────────";
const FULL_SCREEN: &str = "\x1b[?1049h\x1b[H";

/// The screen after this output. Its cursor stands where the output has a `▮`.
fn screen(output: &str) -> Screen {
    let (before, after) = output.split_once('▮').unwrap_or((output, ""));
    let output = format!("{before}\x1b7{after}\x1b8");
    screen_with(40, 12, output.as_bytes())
}

fn line_in(rows: &[&str]) -> Option<InputLine> {
    input_line(&screen(&rows.join("\r\n")))
}

fn in_box(rows: &[&str]) -> Option<InputLine> {
    line_in(&[&[LINE], rows, &[LINE]].concat())
}

#[test]
fn an_input_line_gives_its_text() {
    let cases: &[(&[&str], &str)] = &[
        (&["❯ ▮"], ""),
        (&["❯ ▮\x1b[2mTry \"fix it\""], ""),
        // The first letter of a hint stands under the cursor, and there it is not dim.
        (&["❯ ▮T\x1b[2mry \"fix it\""], ""),
        (&["❯ T▮"], "T"),
        (&["❯ ▮T"], "T"),
        (&["❯ ▮T\x1b[2m  "], "T"),
        (&["❯ /▮\x1b[2mmodel"], "/"),
        (&["❯ /mod▮el\x1b[2m [name]"], "/model"),
        (&["❯ hello you  ▮"], "hello you"),
        (&["❯ hel▮lo"], "hello"),
        (&["❯ one", "  two", "", "  four▮"], "one\ntwo\n\nfour"),
        (&["❯ one▮", "  two", "  three"], "one\ntwo\nthree"),
        (&["❯ \u{4e16}\u{1f600}x▮"], "\u{4e16}\u{1f600}x"),
        (&["❯\u{a0}hello▮"], "hello"),
        (&["! ls▮"], "!ls"),
        (&["! ▮"], "!"),
        (&["! ▮\x1b[2mls"], "!"),
    ];
    for (rows, text) in cases {
        let line = in_box(rows).unwrap_or_else(|| panic!("no input line in {rows:?}"));
        assert!(line.text == *text, "the text of {rows:?}");
        assert!(!line.is_cut, "{rows:?}");
    }
}

#[test]
fn a_line_that_the_person_has_drawn_is_text() {
    let rows = [
        "❯ one",
        "  ────────────────",
        "  two▮",
        "  ────────────────",
    ];
    let line = in_box(&rows);
    let text = "one\n────────────────\ntwo\n────────────────";
    assert!(line.is_some_and(|line| line.text == text));
}

#[test]
fn a_text_that_is_too_long_for_the_box_is_cut() {
    let border = "──── ↑ 3 more ──────────────────────────";
    let line = line_in(&[border, "  four", "  five▮", LINE]);
    assert!(line.is_some_and(|line| line.is_cut && line.text == "four\nfive"));
    // Without the arrow it is the box of something else.
    assert!(line_in(&[LINE, "  four", "  five▮", LINE]).is_none());
    assert!(line_in(&[&format!("{border}▮"), "  five", LINE]).is_none());
}

#[test]
fn a_box_can_be_higher_than_the_screen() {
    let many: String = (0..30).map(|row| format!("  row {row}\r\n")).collect();
    let in_last_row = "\x1b[A\r\x1b[6C";
    let whole_box = format!("{LINE}\r\n❯ first\r\n{many}  last\r\n{LINE}{in_last_row}");
    let Some(line) = input_line(&screen(&whole_box)) else {
        panic!("no input line");
    };
    assert!(line.text.starts_with("first\nrow 0\n") && line.text.ends_with("row 29\nlast"));
}

#[test]
fn everything_else_is_no_input_line() {
    let cases: &[&[&str]] = &[
        &["▮"],
        &["Starting▮"],
        // A menu has its sign further to the right.
        &[LINE, "  Theme", "  ❯ Dark▮", "    Light", LINE],
        &["Do you want to go on?", "❯ 1. Yes▮", "  2. No", LINE],
        &[
            LINE,
            " Do you want to go on?",
            " ❯ 1. Yes▮",
            "   2. No",
            LINE,
        ],
        // An old message, with the cursor behind it.
        &["❯ hello▮"],
        &["⏺ An answer", "", "❯ hello▮", "", LINE, "❯ ", LINE],
        &["─── Done ───", "❯ hello▮", LINE],
        &["  ────────────────", "❯ hello▮", LINE],
        &["Press ↑ for older messages", "  hello▮", LINE],
        &[LINE, "❯ hello▮", ""],
        &[LINE, "❯ hello▮", "Esc to cancel", LINE],
        &[LINE, "❯▮ hello", LINE],
        &[LINE, "❯hello▮", LINE],
        &[LINE, "❯ 1. Yes", " 2. No▮", LINE],
        &[LINE, "❯ hello", &format!("{LINE}▮")],
        // The line writes to a subagent.
        &[
            LINE,
            "❯ hello▮",
            LINE,
            "  esc to go back",
            "  ◯ main",
            "  ⏺ tests",
        ],
        &[LINE, "❯ hello▮", LINE, "", "❯\u{a0}◯ main"],
    ];
    for rows in cases {
        assert!(line_in(rows).is_none(), "{rows:?}");
    }
    let main = [LINE, "❯ hello▮", LINE, "", "  ⏺ main", "  ◯ tests"];
    assert!(line_in(&main).is_some(), "the conversation itself");
}

#[test]
fn the_line_in_the_list_of_all_agents_does_not_count() {
    let with_title = |title| {
        let title = format!("\x1b]0;{title}\x07{LINE}");
        line_in(&[&title, "❯ ▮", LINE])
    };
    assert!(with_title("1 awaiting input · claude agents").is_none());
    assert!(with_title("claude agents").is_none());
    // The title of a conversation can have the same words.
    assert!(with_title("✳ Write claude agents").is_some());
    assert!(with_title("✳ Claude Code").is_some());
}

#[test]
fn text_that_is_put_aside_is_seen() {
    let words = "                    › draft stashed";
    let list = "  /model   Choose a model";
    // In the full-screen view the words stand above the box, and a list covers them from the left.
    let above = |row: &str, text: &str| {
        let box_ = format!("{row}\r\n{LINE}\r\n❯ {text}▮\r\n{LINE}");
        input_line(&screen(&format!("{FULL_SCREEN}\r\n{box_}")))
    };
    // In the classic view they stand below it, and every list takes their place.
    let below = |row: &str, text: &str| line_in(&[LINE, &format!("❯ {text}▮"), LINE, row]);

    let place = |line: Option<InputLine>| line.map(|line| line.place_is_taken);
    assert!(place(above(words, "")) == Some(Some(true)));
    assert!(place(above("", "/mod")) == Some(Some(false)));
    assert!(place(above(list, "/mod")) == Some(None));
    assert!(place(below(words, "")) == Some(Some(true)));
    assert!(place(below("  ? for shortcuts", "hello")) == Some(Some(false)));
    assert!(place(below(list, "/mod")) == Some(None));
    assert!(place(below("  src/main.rs", "look at @src")) == Some(None));

    // Nothing is known if the row above the box is not there.
    let at_the_top = format!("{FULL_SCREEN}{LINE}\r\n❯ ▮\r\n{LINE}");
    assert!(place(input_line(&screen(&at_the_top))) == Some(None));
}

#[test]
fn the_mode_for_screen_readers_has_no_box() {
    let first = "[Screen Reader Mode: on · /config]";
    let text = |rows: &[&str]| {
        let line = line_in(&[&[first], rows].concat())?;
        assert!(line.place_is_taken == Some(true), "nobody knows better");
        Some(line.text)
    };
    assert!(text(&["$ ▮"]).as_deref() == Some(""));
    assert!(text(&["$ ▮T\x1b[2mry \"fix it\""]).as_deref() == Some(""));
    assert!(text(&["$ old", "An answer", "$ one", "two▮"]).as_deref() == Some("one\ntwo"));
    assert!(text(&["$ hello▮", "[Enter to send]", ""]).as_deref() == Some("hello"));
    assert!(text(&["$ hello▮", "1. Yes"]).is_none());
    assert!(text(&["Do you want to go on? ▮"]).is_none());
    assert!(text(&["$5 is enough▮"]).is_none());
    assert!(text(&["$ ", "▮"]).is_none());
    // The shell mode has no sign. So older rows count as its text, and it never seems empty.
    assert!(text(&["$ old", "An answer", " ▮"]).as_deref() == Some("old\nAn answer\n"));
    assert!(text(&["$ ", "", " ▮"]).as_deref() == Some("\n\n"));
    assert!(text(&["ls▮"]).is_none());

    assert!(line_in(&["Hello", "$ ▮"]).is_none(), "another mode");
}

#[test]
fn no_output_makes_it_crash() {
    const PARTS: [&str; 13] = [
        "\r\n────────────\r\n❯ text\x1b7\r\n────────────\x1b8",
        LINE,
        "──── ↑ 3 more ────",
        "❯ ",
        "❯ 1. Yes",
        "! ",
        "$ ",
        "  more text",
        "\r\n",
        "draft stashed",
        "  ◯ main",
        "\x1b[H[Screen Reader Mode: on]\r\n",
        "\x1b[2m",
    ];
    let mut rng = Rng::with_seed(7);
    let mut found = 0;
    for _ in 0..1000 {
        let mut screen = screen_with(rng.u16(20..200), rng.u16(5..50), b"");
        let mut output = Vec::new();
        for _ in 0..rng.usize(1..40) {
            match rng.u8(..8) {
                0 => output.extend(escape_codes(&mut rng, 40)),
                _ => output.extend(rng.choice(PARTS).unwrap_or_default().as_bytes()),
            }
        }
        read(&mut screen, &output);
        found += usize::from(input_line(&screen).is_some());
    }
    assert!(found > 50, "the rule has found only {found} lines");
}
