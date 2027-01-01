use std::time::Duration;

use evomix_protocol::terminal::{Color, Line, Style};
use tokio::time::Instant;

use super::{Said, Screen};

mod edges;
mod modes;
mod resize;
mod sequences;

const NAME: &str = concat!("\x1bP>|EvoMix ", env!("CARGO_PKG_VERSION"), "\x1b\\");
const REPORTS: &str =
    "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

/// Each case: its name, what the program writes, what is drawn, and where the cursor ends.
const DRAWN: &[(&str, &str, &[&str], u16)] = &[
    ("accent", "e\u{301}x", &["e\u{301}x"], 2),
    ("emoji", "\u{1f44b}x", &["\u{1f44b}x"], 3),
    (
        "skin tone",
        "\u{1f44b}\u{1f3fd}x",
        &["\u{1f44b}\u{1f3fd}x"],
        5,
    ),
    (
        "joined emoji",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}x",
        &["\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}x"],
        7,
    ),
    ("symbol of one cell", "\u{2764}\u{fe0f}x", &["\u{2764}x"], 2),
    (
        "symbol of two cells",
        "\u{26a1}\u{fe0f}x",
        &["\u{26a1}\u{fe0f}x"],
        3,
    ),
    ("flag", "\u{1f1e9}\u{1f1ea}x", &["\u{1f1e9}\u{1f1ea}x"], 3),
    (
        "Korean from parts",
        "\u{1112}\u{1161}\u{11ab}x",
        &["\u{1112}\u{1161}\u{11ab}x"],
        3,
    ),
    (
        "half of a wide letter",
        "\u{4e16}\u{754c}\x1b[1;2Hx",
        &[" x\u{754c}"],
        2,
    ),
    (
        "wide at the edge",
        "aaaaaaaaaaaaaaaaaaa\u{4e16}",
        &["aaaaaaaaaaaaaaaaaaa", "\u{4e16}"],
        2,
    ),
    (
        "lines and boxes",
        "\x1b(0lqk\x1b(B",
        &["\u{250c}\u{2500}\u{2510}"],
        3,
    ),
    // The parser once lost the blank when a read ended inside of the letter before it.
    (
        "letters of two bytes",
        "\u{44f} \u{438}x\r\n\u{e9}\r\n\u{e9}",
        &["\u{44f} \u{438}x", "\u{e9}", "\u{e9}"],
        1,
    ),
    ("repeat", "ab\x1b[3bc", &["abbbbc"], 6),
    (
        "insert and delete",
        "abcdef\x1b[1;3H\x1b[2@\x1b[1;1H\x1b[P",
        &["b  cdef"],
        0,
    ),
    (
        "region",
        "1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[3;1H\nX",
        &["1", "3", "X", "4"],
        1,
    ),
    ("tab", "a\tb", &["a       b"], 9),
    (
        "second screen and back",
        "main\x1b[?1049halt\x1b[?1049lx",
        &["mainx"],
        5,
    ),
    ("marked screen", "\x1b[?2026habc\x1b[?2026l", &["abc"], 3),
];

fn text(line: &Line) -> String {
    line.runs.iter().map(|run| run.text.as_str()).collect()
}

/// The rows that have text, from the top.
fn rows(screen: &Screen) -> Vec<String> {
    (0..i32::from(screen.rows()))
        .map(|row| text(&screen.line(row)))
        .filter(|row| !row.is_empty())
        .collect()
}

fn read(screen: &mut Screen, bytes: &[u8]) -> Said {
    screen.read(bytes).unwrap_or_default()
}

#[test]
fn what_is_drawn_is_right_however_the_output_is_cut() {
    for &(name, output, expected, cursor) in DRAWN {
        let mut whole = Screen::new(20, 4, 0);
        assert!(whole.read(output.as_bytes()).is_ok(), "{name}");
        assert!(rows(&whole) == expected, "{name}, in one piece");
        assert_eq!(whole.cursor().column, cursor, "{name}, in one piece");
        for cut in 0..=output.len() {
            let mut screen = Screen::new(20, 4, 0);
            let (first, second) = output.as_bytes().split_at(cut);
            assert!(screen.read(first).is_ok(), "{name}");
            assert!(screen.read(second).is_ok(), "{name}");
            assert!(rows(&screen) == expected, "{name}, cut at {cut}");
            assert_eq!(screen.cursor().column, cursor, "{name}, cut at {cut}");
        }
    }
}

#[test]
fn attributes_become_runs() {
    let mut screen = Screen::new(40, 4, 0);
    read(&mut screen, b"\x1b[1mb\x1b[0;2;3;4;7;8;9mx");
    let runs = screen.line(0).runs;
    assert_eq!(runs.len(), 2);
    assert!(runs[0].text == "b");
    assert!(runs[1].text == "x");
    assert_eq!(
        runs[0].style,
        Style {
            bold: true,
            ..Style::default()
        }
    );
    assert_eq!(
        runs[1].style,
        Style {
            dim: true,
            italic: true,
            underlined: true,
            inverse: true,
            hidden: true,
            struck_through: true,
            ..Style::default()
        }
    );
}

#[test]
fn every_kind_of_underline_counts() {
    let mut screen = Screen::new(40, 4, 0);
    read(
        &mut screen,
        b"\x1b[4:2ma\x1b[4:3mb\x1b[4:4mc\x1b[4:5md\x1b[4:0me",
    );
    let runs = screen.line(0).runs;
    let shown = runs
        .iter()
        .map(|run| (run.text.as_str(), run.style.underlined));
    assert!(shown.eq([("abcd", true), ("e", false)]));
}

#[test]
fn colors_become_runs() {
    let mut screen = Screen::new(40, 4, 0);
    read(&mut screen, b"\x1b[0;31;103mc\x1b[38;5;208;48;2;1;2;3md");
    let runs = screen.line(0).runs;
    assert_eq!(runs.len(), 2);
    assert!(runs[0].text == "c");
    assert!(runs[1].text == "d");
    assert_eq!(
        runs[0].style,
        Style {
            text: Some(Color::Numbered(1)),
            background: Some(Color::Numbered(11)),
            ..Style::default()
        }
    );
    assert_eq!(
        runs[1].style,
        Style {
            text: Some(Color::Numbered(208)),
            background: Some(Color::Exact {
                red: 1,
                green: 2,
                blue: 3,
            }),
            ..Style::default()
        }
    );
}

#[test]
fn a_link_ends_where_the_program_ends_it() {
    let mut screen = Screen::new(40, 4, 0);
    read(&mut screen, b"\x1b]8;;https://a.example\x07ab\x1b]8;;\x07c");
    let runs = screen.line(0).runs;
    assert_eq!(runs.len(), 2);
    assert!(runs[0].text == "ab");
    assert!(runs[0].link.as_deref() == Some("https://a.example"));
    assert!(runs[1].text == "c");
    assert!(runs[1].link.is_none());
}

#[test]
fn text_is_wrapped_again_when_the_width_changes() {
    let mut screen = Screen::new(20, 4, 1000);
    read(&mut screen, b"0123456789abcdefghij0123456789");
    assert!(screen.resize(10, 4).is_ok());
    assert!(rows(&screen) == ["abcdefghij", "0123456789"]);
    let above = screen.above();
    assert_eq!(above.end - above.start, 1);
    assert!(text(&screen.line(-1)) == "0123456789");
    assert!(screen.resize(20, 4).is_ok());
    assert!(rows(&screen) == ["0123456789abcdefghij", "0123456789"]);
    assert!(screen.above().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_unfinished_screen_shows_nothing_until_it_ends_or_150_ms_are_over() {
    let mut screen = Screen::new(20, 4, 0);
    let drawn = screen.drawn();
    let begun = Instant::now();
    read(&mut screen, b"\x1b[?2026ha");
    // More output does not make the wait longer, not even a second beginning.
    tokio::time::advance(Duration::from_millis(100)).await;
    read(&mut screen, b"b\x1b[?2026hc");
    assert!(screen.line(0).runs.is_empty());
    assert_eq!(screen.drawn(), drawn);
    assert_eq!(screen.deadline(), Some(begun + Duration::from_millis(150)));
    assert!(screen.give_up_waiting().is_ok());
    assert!(text(&screen.line(0)) == "abc");
    assert_eq!(screen.drawn(), drawn + 1);
    assert_eq!(screen.deadline(), None);
}

#[test]
fn what_a_person_reads_is_what_letter_gives() {
    let mut screen = Screen::new(20, 4, 0);
    read(&mut screen, "\u{4e16}a".as_bytes());
    let letter_at = |row: i32, column: u16| screen.letter(row, column).map(|(letter, _)| letter);
    assert!(letter_at(0, 0) == Some('\u{4e16}'));
    assert!(letter_at(0, 1).is_none());
    assert!(letter_at(0, 2) == Some('a'));
    assert!(letter_at(4, 0).is_none());
    assert!(letter_at(0, 20).is_none());
    assert!(letter_at(-1, 0).is_none());
}

#[test]
fn the_first_line_is_remembered() {
    let mut screen = Screen::new(40, 4, 0);
    read(&mut screen, b"\x1b[2J[Screen Reader");
    assert!(screen.first_line().is_empty());
    read(&mut screen, " Mode: on \u{b7} x]\r\nmore".as_bytes());
    assert!(screen.first_line() == "[Screen Reader Mode: on \u{b7} x]");
    read(&mut screen, b"\x1b[2J\x1b[Hother\r\nmore");
    assert!(screen.first_line() == "[Screen Reader Mode: on \u{b7} x]");
}

#[test]
fn the_first_line_is_found_above_the_screen() {
    let lines: String = (1..=80).map(|line| format!("line {line}\r\n")).collect();
    let cases = [
        (format!("\r\n{lines}"), "line 1"),
        (format!("\x1b[?2026h{lines}\x1b[?2026l"), "line 1"),
        ("one\r\n\x1b[2J\x1b[Htwo\r\n".to_owned(), "one"),
        // It is not what a program shows on the second screen in the same read.
        ("one\r\n\x1b[?1049h\x1b[Hmenu\r\n".to_owned(), ""),
        (
            "one\r\n\x1b[?1049h\x1b[Hmenu\r\n\x1b[?1049l".to_owned(),
            "one",
        ),
    ];
    for (output, expected) in cases {
        let mut screen = Screen::new(20, 4, 1000);
        read(&mut screen, output.as_bytes());
        assert!(screen.first_line() == expected, "{expected}");
    }
}

#[test]
fn only_the_rows_that_changed_are_taken() {
    // With lines above the screen, the emulator counts the rows from another place.
    for lines in [0, 10] {
        let mut screen = Screen::new(20, 4, 1000);
        read(&mut screen, "\n".repeat(lines).as_bytes());
        assert_eq!(screen.take_changed_rows(), [0, 1, 2, 3], "{lines} lines");
        read(&mut screen, b"\x1b[1;1Hx");
        assert!(screen.take_changed_rows().contains(&0), "{lines} lines");
        // The cursor leaves the first row.
        read(&mut screen, b"\x1b[4;1Hy");
        assert_eq!(screen.take_changed_rows(), [0, 3], "{lines} lines");
    }
}

#[test]
fn the_screen_can_be_shared_between_threads() {
    fn is_send<T: Send>() {}
    is_send::<Screen>();
}
