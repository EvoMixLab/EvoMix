//! What the program has asked for.

use super::read;
use crate::terminal::Screen;
use crate::terminal::screen::modes::MouseModes;

#[test]
fn a_view_hears_what_the_program_wants() {
    let mut screen = Screen::new(20, 4, 0);
    // The mouse, the full screen, marked pastes and the other arrow keys.
    let mut after = |output: String| {
        read(&mut screen, output.as_bytes());
        let wants = screen.wants();
        [
            wants.mouse,
            wants.full_screen,
            wants.marked_paste,
            wants.application_arrows,
        ]
        .map(u8::from)
    };
    let cases = [
        (1000, [1, 0, 0, 0]),
        (1002, [1, 0, 0, 0]),
        (1003, [1, 0, 0, 0]),
        (1006, [0, 0, 0, 0]),
        (1049, [0, 1, 0, 0]),
        (2004, [0, 0, 1, 0]),
        (1, [0, 0, 0, 1]),
    ];
    for (mode, expected) in cases {
        assert_eq!(after(format!("\x1b[?{mode}h")), expected, "mode {mode}");
        assert_eq!(after(format!("\x1b[?{mode}l")), [0; 4], "mode {mode}");
    }
}

#[test]
fn the_cursor_can_be_hidden() {
    let mut screen = Screen::new(20, 4, 0);
    assert!(screen.cursor_is_shown());
    read(&mut screen, b"\x1b[?25l");
    assert!(!screen.cursor_is_shown());
}

#[test]
fn the_mouse_and_the_wheel_follow_the_program() {
    let mut screen = Screen::new(20, 4, 0);
    assert_eq!(screen.mouse(), MouseModes::default());
    read(&mut screen, b"\x1b[?1049h");
    assert!(screen.mouse().wheel_is_arrows);
    assert!(!screen.wants().mouse);
    read(&mut screen, b"\x1b[?1002h\x1b[?1006h");
    let asked = MouseModes {
        drags: true,
        as_text: true,
        ..MouseModes::default()
    };
    assert_eq!(screen.mouse(), asked);
    assert!(screen.wants().mouse);
    read(&mut screen, b"\x1b[?1002l\x1b[?1006l\x1b[?1007l");
    assert_eq!(screen.mouse(), MouseModes::default());
    read(&mut screen, b"\x1b[?1049l");
    assert!(!screen.mouse().wheel_is_arrows);
}

#[test]
fn clicks_drags_and_moves_are_told_apart() {
    let mut screen = Screen::new(20, 4, 0);
    let mut kinds = |mode: u16| {
        read(&mut screen, format!("\x1b[?{mode}h").as_bytes());
        let mouse = screen.mouse();
        (mouse.clicks, mouse.drags, mouse.moves)
    };
    assert_eq!(kinds(1000), (true, false, false));
    assert_eq!(kinds(1002), (false, true, false));
    assert_eq!(kinds(1003), (false, false, true));
}
