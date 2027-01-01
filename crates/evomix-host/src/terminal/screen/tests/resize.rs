use evomix_protocol::terminal::{Cell, Color};

use super::{Screen, read};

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
fn a_saved_position_outlives_a_new_size() {
    let mut screen = Screen::new(80, 10, 1000);
    read(&mut screen, b"\x1b[3;6H\x1b7\x1b[1;1H");
    assert!(screen.resize(100, 10).is_ok());
    read(&mut screen, b"\x1b8");
    assert!(screen.cursor() == Cell { column: 5, row: 2 });
}
