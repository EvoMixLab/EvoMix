use evomix_protocol::terminal::{Cell, Color};

use super::{Screen, read, rows};

const BLUE_LINE: &str = "\x1b[44mblue\r\n\x1b[m";

/// Whether the background of any cell that can be read is blue.
fn has_blue(screen: &Screen) -> bool {
    let above = screen.above();
    let first = -((above.end - above.start) as i32);
    (first..i32::from(screen.rows())).any(|row| {
        (0..screen.columns()).any(|column| {
            let letter = screen.letter(row, column);
            letter.is_some_and(|(_, style)| style.background == Some(Color::Numbered(4)))
        })
    })
}

fn read_lines(screen: &mut Screen, line: &str, count: usize) {
    for _ in 0..count {
        read(screen, line.as_bytes());
    }
}

#[test]
fn a_wider_window_keeps_no_old_color() {
    let mut screen = Screen::new(80, 10, 1000);
    read_lines(&mut screen, BLUE_LINE, 1100);
    assert!(has_blue(&screen), "the lines are blue at first");
    assert!(screen.resize(100, 10).is_ok());
    read_lines(&mut screen, "plain\r\n", 1200);
    assert!(!has_blue(&screen), "an old color is left");
}

#[test]
fn the_second_screen_keeps_no_old_color_from_before_a_wider_window() {
    let mut screen = Screen::new(80, 10, 1000);
    read(&mut screen, b"\x1b[?1049h\x1b[44m\x1b[2J\x1b[m\x1b[?1049l");
    assert!(screen.resize(100, 10).is_ok());
    read(&mut screen, b"\x1b[?1049h");
    assert!(!has_blue(&screen), "an old color is left");
}

#[test]
fn the_second_screen_keeps_no_old_color_when_it_gets_wider() {
    let mut screen = Screen::new(80, 10, 1000);
    read(&mut screen, b"\x1b[?1049h\x1b[44m\x1b[2J\x1b[m");
    assert!(screen.resize(100, 10).is_ok());
    assert!(has_blue(&screen), "a new size alone clears nothing");
    read(&mut screen, b"\x1b[2J");
    assert!(!has_blue(&screen), "an old color is left");
}

#[test]
fn the_first_screen_keeps_no_old_color_if_the_second_one_got_wider() {
    let mut screen = Screen::new(80, 10, 1000);
    read_lines(&mut screen, BLUE_LINE, 1100);
    read(&mut screen, b"\x1b[?1049h");
    assert!(screen.resize(100, 10).is_ok());
    read(&mut screen, b"\x1b[?1049l");
    read_lines(&mut screen, "plain\r\n", 1200);
    assert!(!has_blue(&screen), "an old color is left");
}

#[test]
fn whatever_follows_in_the_same_output_finds_no_old_color_on_the_first_screen() {
    for output in ["\x1b[?1049l\x1b[2J\x1b[3J\x1b[H", "\x1bc"] {
        let mut screen = Screen::new(80, 10, 1000);
        read_lines(&mut screen, BLUE_LINE, 1100);
        read(&mut screen, b"\x1b[?1049h");
        assert!(screen.resize(100, 10).is_ok());
        read(&mut screen, output.as_bytes());
        assert!(!has_blue(&screen), "{output:?} leaves an old color");
        read_lines(&mut screen, "plain\r\n", 1200);
        assert!(!has_blue(&screen), "an old color comes back: {output:?}");
    }
}

#[test]
fn several_sizes_on_the_second_screen_leave_no_old_color_on_the_first_one() {
    let mut screen = Screen::new(80, 10, 1000);
    read_lines(&mut screen, BLUE_LINE, 1100);
    read(&mut screen, b"\x1b[?1049h");
    for (columns, rows) in [(100, 10), (100, 5)] {
        assert!(screen.resize(columns, rows).is_ok());
    }
    read(&mut screen, b"\x1b[?1049l");
    read_lines(&mut screen, "plain\r\n", 1200);
    assert!(!has_blue(&screen), "an old color is left");
}

#[test]
fn the_second_screen_stays_as_it_is_when_it_gets_wider() {
    let mut screen = Screen::new(80, 10, 1000);
    read(&mut screen, b"first\x1b[?1049h\x1b[2;3H\x1b7\x1b[Hsecond");
    assert!(screen.resize(100, 12).is_ok());
    assert!(screen.is_full_screen() && rows(&screen)[0] == "second");
    assert!(screen.cursor() == Cell { column: 6, row: 0 });
    read(&mut screen, b"\x1b8");
    assert!(
        screen.cursor() == Cell { column: 2, row: 1 },
        "what it saved"
    );
    read(&mut screen, b"\x1b[?1049l");
    assert!(rows(&screen)[0] == "first");
    assert!(screen.cursor() == Cell { column: 5, row: 0 });
}

#[test]
fn a_saved_position_outlives_a_new_size() {
    let mut screen = Screen::new(80, 10, 1000);
    read(&mut screen, b"\x1b[3;6H\x1b7\x1b[1;1H");
    assert!(screen.resize(100, 10).is_ok());
    read(&mut screen, b"\x1b8");
    assert!(screen.cursor() == Cell { column: 5, row: 2 });
}

/// The rows that the emulator has made for this screen, with those that nobody can see. Only its
/// debug text has them all.
fn rows_made(screen: &Screen) -> usize {
    let text = format!("{:?}", screen.term.grid());
    text.matches("Row {").count()
}

#[test]
fn no_spare_rows_stay_behind_after_a_new_size() {
    let mut screen = Screen::new(20, 10, 1000);
    read_lines(&mut screen, "plain\r\n", 1100);
    for rows in [11, 30, 12] {
        assert!(screen.resize(20, rows).is_ok());
        read_lines(&mut screen, "plain\r\n", 30);
        assert!(screen.above().end - screen.above().start == 1000);
        assert_eq!(rows_made(&screen), 1000 + usize::from(rows));
    }
    read(&mut screen, b"\x1b[?1049h");
    assert_eq!(rows_made(&screen), 12, "the second screen was hidden");
    assert!(screen.resize(20, 13).is_ok());
    assert_eq!(rows_made(&screen), 13, "on the second screen");
    read(&mut screen, b"\x1b[?1049l");
    read_lines(&mut screen, "plain\r\n", 30);
    assert_eq!(rows_made(&screen), 1013, "back on the first screen");
}

#[test]
fn after_a_new_size_a_screen_is_not_finished_until_the_program_has_drawn_it_again() {
    let mut screen = Screen::new(20, 10, 0);
    read(&mut screen, b"text");
    assert!(screen.redraws_until().is_none());
    for (begins, ends) in [
        (&b""[..], &b"x"[..]),
        (b"\x1b[?2026hhalf", b" whole\x1b[?2026l"),
    ] {
        let columns = screen.columns() + 1;
        assert!(screen.resize(columns, 10).is_ok());
        assert!(screen.redraws_until().is_some());
        read(&mut screen, begins);
        assert!(begins.is_empty() || screen.redraws_until().is_some());
        read(&mut screen, ends);
        assert!(screen.redraws_until().is_none(), "the program has drawn it");
        assert!(screen.resize(columns, 10).is_ok());
        assert!(screen.redraws_until().is_none(), "it has this size already");
    }

    assert!(screen.resize(30, 10).is_ok());
    read(&mut screen, b"\x1b[?2026hhalf");
    assert!(screen.give_up_waiting().is_ok());
    assert!(screen.redraws_until().is_none(), "nobody waits for the end");
}
