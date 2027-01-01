//! What a program does at the edges of the limits and of a marked screen.

use std::time::Duration;

use fastrand::Rng;
use tokio::time::Instant;
use unicode_width::UnicodeWidthChar;

use super::{read, rows, text};
use crate::terminal::Screen;

#[test]
fn a_title_that_is_taken_back_is_gone() {
    let mut screen = Screen::new(20, 4, 0);
    read(&mut screen, b"\x1b[22t\x1b]0;one\x07");
    assert!(screen.title() == "one");
    read(&mut screen, b"\x1b[23t");
    assert!(screen.title().is_empty());
}

#[test]
fn the_beginning_of_a_marked_screen_alone_counts_as_unfinished() {
    let mut screen = Screen::new(20, 4, 0);
    let drawn = screen.drawn();
    read(&mut screen, b"\x1b[?2026h");
    assert_eq!(screen.drawn(), drawn);
    assert!(screen.deadline().is_some());
    read(&mut screen, b"\x1b[?2026l");
    assert_eq!(screen.drawn(), drawn + 1);
    assert!(screen.deadline().is_none());
}

#[test]
fn a_new_screen_can_go_on_with_the_numbers_of_another_one() {
    let mut screen = Screen::new(20, 4, 1000).numbered_from(500);
    assert_eq!(screen.above(), 500..500);
    read(&mut screen, "x\r\n".repeat(13).as_bytes());
    assert_eq!(screen.above(), 500..510);
}

#[test]
fn the_same_size_changes_no_number() {
    let mut screen = Screen::new(20, 4, 1000);
    read(&mut screen, "x\r\n".repeat(50).as_bytes());
    let above = screen.above();
    assert!(screen.resize(20, 4).is_ok());
    assert_eq!(screen.above(), above);
}

#[test]
fn a_new_size_behind_the_second_screen_gives_new_numbers_only_once() {
    let mut screen = Screen::new(20, 4, 1000);
    read(&mut screen, "x\r\n".repeat(50).as_bytes());
    read(&mut screen, b"\x1b[?1049h");
    assert!(screen.resize(30, 4).is_ok());
    read(&mut screen, b"\x1b[?1049l");
    let above = screen.above();
    read(&mut screen, b"x\r\n");
    assert_eq!(screen.above(), above.start..above.end + 1);
}

#[test]
fn a_marked_screen_that_is_too_long_is_shown() {
    let mut screen = Screen::new(20, 4, 0);
    read(&mut screen, b"\x1b[?2026h");
    let drawn = screen.drawn();
    let line = b"0123456789\r\n".repeat(100);
    let reads = (0..100).take_while(|_| {
        read(&mut screen, &line);
        screen.drawn() == drawn
    });
    assert_eq!(reads.count(), (64 << 10) / line.len());
    assert!(rows(&screen) == ["0123456789"; 3]);
    assert!(screen.deadline().is_none());
}

#[tokio::test(start_paused = true)]
async fn each_marked_screen_gets_its_own_150_ms() {
    let mut screen = Screen::new(20, 4, 0);
    read(&mut screen, b"\x1b[?2026ha");
    let drawn = screen.drawn();
    tokio::time::advance(Duration::from_millis(100)).await;
    read(&mut screen, b"\x1b[?2026l\x1b[?2026hb");
    let end = Instant::now() + Duration::from_millis(150);
    assert_eq!(screen.deadline(), Some(end));
    assert_eq!(screen.drawn(), drawn + 1);
}

#[test]
fn what_is_given_up_on_counts_like_a_finished_screen() {
    let mut screen = Screen::new(20, 4, 1000);
    read(&mut screen, b"\x1b[?2026hone\r\ntwo\x1b[6n");
    assert!(screen.first_line().is_empty());
    let said = screen.give_up_waiting().unwrap_or_default();
    assert!(said.answers == b"\x1b[2;4R");
    assert!(screen.first_line() == "one");
    let lines = "\r\n".repeat(10);
    read(&mut screen, format!("\x1b[?2026h{lines}").as_bytes());
    assert!(screen.above().is_empty());
    assert!(screen.give_up_waiting().is_ok());
    assert_eq!(screen.above(), 0..8);
    // Outside of a marked screen there is nothing to give up on.
    let drawn = screen.drawn();
    assert!(screen.give_up_waiting().is_ok());
    assert_eq!(screen.drawn(), drawn);
}

#[test]
fn looking_changes_no_number() {
    let mut screen = Screen::new(20, 4, 1000);
    read(&mut screen, "x\r\n".repeat(50).as_bytes());
    let above = screen.above();
    screen.take_changed_rows();
    read(&mut screen, b"\x1b[?1049hy");
    assert!(screen.above().is_empty());
    screen.take_changed_rows();
    read(&mut screen, b"\x1b[?1049l\r\n");
    assert_eq!(screen.above(), above.start..above.end + 1);
}

#[test]
fn blanks_at_the_end_stay_only_if_they_can_be_seen() {
    let cases = [
        ("\x1b[7ma  ", "a  "),
        ("\x1b[4ma  ", "a  "),
        ("\x1b[4:3ma  ", "a  "),
        ("\x1b[9ma  ", "a  "),
        ("\x1b[41ma  ", "a  "),
        ("\x1b]8;;https://a.example\x07a  ", "a  "),
        ("a \u{301}", "a \u{301}"),
        // The emulator makes a tab of the blank, and keeps its mark.
        (" \u{301}\r\t", " \u{301}"),
        ("\x1b[1;2;3;8;31;58;5;1ma  \t", "a"),
    ];
    for (output, expected) in cases {
        let mut screen = Screen::new(20, 4, 0);
        read(&mut screen, output.as_bytes());
        assert!(
            text(&screen.line(0)) == expected,
            "{}",
            output.escape_debug()
        );
    }
}

#[test]
fn the_links_of_a_line_keep_64_kib_of_addresses() {
    let address = "a".repeat(2048);
    let mut screen = Screen::new(200, 4, 0);
    // The emulator keeps the address once, but all letters except the last are runs of their own.
    let letters = "\x1b[1mx\x1b[my".repeat(99) + "yy";
    read(
        &mut screen,
        format!("\x1b]8;;{address}\x07{letters}").as_bytes(),
    );
    let runs = screen.line(0).runs;
    assert_eq!(runs.len(), 198);
    let linked = runs.iter().take_while(|run| run.link.is_some()).count();
    assert_eq!(linked, 32);
    assert!(runs[32..].iter().all(|run| run.link.is_none()));
}

#[test]
fn half_of_a_wide_letter_is_a_blank() {
    let cases = [
        ("\x1b[1;1H\x1b[X", "  \u{754c}|"),
        ("\x1b[1;2H\x1b[X", "  \u{754c}|"),
        ("\x1b[1;1H\x1b[P", " \u{754c}|"),
        ("\x1b[1;2H\x1b[P", " \u{754c}|"),
        ("\x1b[1;2H\x1b[@", "   \u{754c}|"),
        ("\x1b[1;2H\x1b[K", ""),
    ];
    for (sequence, expected) in cases {
        let mut screen = Screen::new(20, 4, 0);
        let output = format!("\u{4e16}\u{301}\u{754c}|{sequence}");
        read(&mut screen, output.as_bytes());
        let drawn = text(&screen.line(0));
        assert!(drawn == expected, "{}", sequence.escape_debug());
    }
}

#[test]
fn what_is_drawn_after_a_narrower_second_screen_is_whole() {
    let cases = [
        ("ab\u{4e16}", 3, "abx"),
        ("abc\u{4e16}", 4, "ab\u{754c}"),
        ("\u{4e16}\u{4e16}\u{4e16}", 5, "a\u{754c}\u{754c}"),
    ];
    for (before, columns, after) in cases {
        let mut screen = Screen::new(columns + 1, 4, 0);
        let output = format!("\x1b[?1049h{before}\r\nabcdefgh\x1b[4;1H{before}");
        read(&mut screen, output.as_bytes());
        assert!(screen.resize(columns, 4).is_ok());
        let narrow = &"abcdefgh"[..usize::from(columns)];
        assert!(text(&screen.line(1)) == narrow, "{columns} columns");
        for row in [0, 3] {
            let output = format!("\x1b[{};1H{after}", row + 1);
            read(&mut screen, output.as_bytes());
            assert!(text(&screen.line(row)) == after, "{columns} columns");
        }
    }
}

#[test]
fn every_letter_of_a_line_stands_in_its_column() {
    let parts = "a|\u{4e16}|\u{754c}\u{301}|\r|\n|\t|\x1b[C|\x1b[2D|\x1b[H|\x1b[X|\x1b[3X|\x1b[K|\x1b[1K|\
        \x1b[P|\x1b[@|\x1b[4h|\x1b[4l|\x1b[?7l|\x1b[?7h|\x1b[?1049h|\x1b[?1049l";
    let parts: Vec<&str> = parts.split('|').collect();
    let mut rng = Rng::with_seed(60);
    for history in 0..2_000 {
        let mut screen = Screen::new(9, 4, 10);
        for _ in 0..60 {
            read(&mut screen, parts[rng.usize(..parts.len())].as_bytes());
            if rng.u8(..20) == 0 {
                assert!(screen.resize(rng.u16(5..12), 4).is_ok());
            }
            for row in 0..4 {
                let mut column = 0;
                for letter in text(&screen.line(row)).chars() {
                    let width = letter.width().unwrap_or_default() as u16;
                    let stands = |column| screen.letter(row, column).map(|(letter, _)| letter);
                    assert!(
                        width == 0 || stands(column) == Some(letter),
                        "history {history}"
                    );
                    column += width;
                }
                assert!(column <= screen.columns(), "history {history}");
            }
        }
    }
}
