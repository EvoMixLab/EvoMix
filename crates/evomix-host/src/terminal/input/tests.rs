use evomix_protocol::terminal::{Button, Cell, Input, MouseAction};

use super::{CLEANED, bytes, clean};
use crate::terminal::Screen;

/// The mode of xterm that reports clicks, and the text form of its reports.
const TEXT_FORM: &str = "\x1b[?1000h\x1b[?1006h";

fn screen_of(columns: u16, output: &str) -> Screen {
    let mut screen = Screen::new(columns, 50, 0);
    assert!(screen.read(output.as_bytes()).is_ok(), "the output is read");
    screen
}

/// What the program gets for `input` after `output`, on a screen of 200 by 50 cells.
fn sent(output: &str, input: &Input) -> Vec<u8> {
    bytes(input, &screen_of(200, output), "\n")
}

fn keys(text: &str) -> Input {
    Input::Keys(text.to_owned())
}

fn at(column: u16, row: u16) -> Cell {
    Cell { column, row }
}

/// A mouse action at column 4 and row 9, counted from 0, with no key held.
fn mouse(action: MouseAction) -> Input {
    Input::Mouse {
        action,
        at: at(4, 9),
        shift: false,
        option: false,
        control: false,
    }
}

fn wheel(lines: i16) -> Input {
    mouse(MouseAction::Wheel { lines })
}

#[test]
fn keys_pass_unchanged() {
    for text in ["a", "\x1b[A", "\u{4f60}\u{597d}"] {
        assert!(
            sent("", &keys(text)) == text.as_bytes(),
            "keys pass unchanged"
        );
    }
}

#[test]
fn a_line_break_is_the_one_of_the_program() {
    let line_break = |text| bytes(&Input::LineBreak, &screen_of(200, ""), text);
    assert!(line_break("\n") == b"\n", "a line feed");
    assert!(line_break("\r") == b"\r", "a return");
}

#[test]
fn a_paste_is_marked_only_when_the_program_asks() {
    let paste = Input::Paste("a\r\nb\x1b[201~c".to_owned());
    assert!(
        sent("\x1b[?2004h", &paste) == b"\x1b[200~a\nb[201~c\x1b[201~",
        "marked"
    );
    assert!(
        sent("", &paste) == b"a\rb[201~c",
        "without marks a line break is a return"
    );
}

#[test]
fn nothing_is_pasted_when_nothing_is_left() {
    let paste = Input::Paste("\x1b".to_owned());
    for output in ["", "\x1b[?2004h"] {
        assert!(sent(output, &paste).is_empty(), "no marks for nothing");
    }
}

#[test]
fn an_empty_paste_passes_in_its_marks() {
    let paste = Input::Paste(String::new());
    assert!(
        sent("\x1b[?2004h", &paste) == b"\x1b[200~\x1b[201~",
        "marked"
    );
    assert!(sent("", &paste).is_empty(), "nothing without marks");
}

#[test]
fn an_empty_text_of_the_host_is_no_paste() {
    assert!(
        super::paste("", true).is_empty(),
        "no look at the clipboard"
    );
}

#[test]
fn a_press_without_a_mouse_mode_is_nothing() {
    assert!(sent("", &mouse(MouseAction::Press(Button::Left))).is_empty());
}

#[test]
fn clicks_and_the_wheel_in_the_text_form() {
    let sent_now = |input| sent(TEXT_FORM, &input);
    let press = MouseAction::Press(Button::Left);
    assert!(sent_now(mouse(press)) == b"\x1b[<0;5;10M", "a press");
    let release = MouseAction::Release(Button::Left);
    assert!(sent_now(mouse(release)) == b"\x1b[<0;5;10m", "a release");
    let held = Input::Mouse {
        action: MouseAction::Press(Button::Right),
        at: at(4, 9),
        shift: true,
        option: true,
        control: true,
    };
    assert!(
        sent_now(held) == b"\x1b[<30;5;10M",
        "a press with the keys held"
    );
    assert!(
        sent_now(wheel(2)) == b"\x1b[<65;5;10M\x1b[<65;5;10M",
        "two rows down"
    );
    assert!(sent_now(wheel(-1)) == b"\x1b[<64;5;10M", "one row up");
    let far = sent_now(wheel(-500));
    assert!(
        far == b"\x1b[<64;5;10M".repeat(50),
        "one event for each row of the screen"
    );
    let middle = MouseAction::Press(Button::Middle);
    assert!(
        sent_now(mouse(middle)) == b"\x1b[<1;5;10M",
        "the middle button is 1"
    );
    let controlled = Input::Mouse {
        action: MouseAction::Wheel { lines: 1 },
        at: at(4, 9),
        shift: false,
        option: false,
        control: true,
    };
    assert!(
        sent_now(controlled) == b"\x1b[<81;5;10M",
        "the keys count for the wheel as well"
    );
}

#[test]
fn clicks_and_the_wheel_arrive_in_every_mode() {
    for mode in [1000, 1002, 1003] {
        let output = format!("\x1b[?{mode}h\x1b[?1006h");
        let press = mouse(MouseAction::Press(Button::Left));
        assert!(sent(&output, &press) == b"\x1b[<0;5;10M", "{mode}");
        let release = mouse(MouseAction::Release(Button::Left));
        assert!(sent(&output, &release) == b"\x1b[<0;5;10m", "{mode}");
        assert!(sent(&output, &wheel(-1)) == b"\x1b[<64;5;10M", "{mode}");
    }
}

#[test]
fn moves_are_sent_only_as_the_program_asks() {
    let moves = |mode, button| sent(mode, &mouse(MouseAction::Move(button)));
    let clicks_only = TEXT_FORM;
    assert!(
        moves(clicks_only, Some(Button::Left)).is_empty(),
        "no moves in clicks mode"
    );
    assert!(
        moves(clicks_only, None).is_empty(),
        "no moves in clicks mode"
    );
    let drags = "\x1b[?1002h\x1b[?1006h";
    assert!(
        moves(drags, Some(Button::Left)) == b"\x1b[<32;5;10M",
        "a drag"
    );
    assert!(
        moves(drags, None).is_empty(),
        "no move without a button while dragging"
    );
    let all = "\x1b[?1003h\x1b[?1006h";
    assert!(
        moves(all, None) == b"\x1b[<35;5;10M",
        "a move without a button"
    );
    assert!(
        moves(all, Some(Button::Left)) == b"\x1b[<32;5;10M",
        "a drag among all moves"
    );
}

#[test]
fn the_keys_that_are_held_count_for_a_release_and_a_move() {
    let held = |action| Input::Mouse {
        action,
        at: at(4, 9),
        shift: true,
        option: true,
        control: true,
    };
    let release = held(MouseAction::Release(Button::Right));
    assert!(sent(TEXT_FORM, &release) == b"\x1b[<30;5;10m");
    assert!(
        sent("\x1b[?1000h", &release) == b"\x1b[M?%*",
        "in the old form"
    );
    let moves = held(MouseAction::Move(None));
    assert!(sent("\x1b[?1003h\x1b[?1006h", &moves) == b"\x1b[<63;5;10M");
}

#[test]
fn clicks_in_the_form_with_utf_8() {
    let output = "\x1b[?1000h\x1b[?1005h";
    let far = Input::Mouse {
        action: MouseAction::Press(Button::Left),
        at: at(299, 9),
        shift: false,
        option: false,
        control: false,
    };
    let sent = bytes(&far, &screen_of(300, output), "\n");
    // Column 300 and 32 more.
    assert!(sent == "\x1b[M \u{14c}*".as_bytes(), "a place above 223");
}

#[test]
fn clicks_in_the_old_form() {
    let old = "\x1b[?1000h";
    let held = Input::Mouse {
        action: MouseAction::Press(Button::Right),
        at: at(4, 9),
        shift: true,
        option: false,
        control: false,
    };
    assert!(sent(old, &held) == b"\x1b[M&%*", "Shift is held");
    assert!(
        sent(old, &mouse(MouseAction::Press(Button::Left))) == b"\x1b[M %*",
        "a press"
    );
    let release = MouseAction::Release(Button::Left);
    assert!(
        sent(old, &mouse(release)) == b"\x1b[M#%*",
        "a release has code 3"
    );
    let far = Input::Mouse {
        action: MouseAction::Press(Button::Left),
        at: at(223, 9),
        shift: false,
        option: false,
        control: false,
    };
    let wide = bytes(&far, &screen_of(300, old), "\n");
    assert!(wide.is_empty(), "a place above 223 has no byte");
    let last_byte = Input::Mouse {
        action: MouseAction::Press(Button::Left),
        at: at(222, 9),
        shift: false,
        option: false,
        control: false,
    };
    let widest = bytes(&last_byte, &screen_of(300, old), "\n");
    assert!(
        widest == [0x1b, b'[', b'M', 32, 255, 42],
        "column 223 is the last byte"
    );
}

#[test]
fn a_place_outside_the_screen_counts_as_its_edge() {
    let outside = Input::Mouse {
        action: MouseAction::Press(Button::Left),
        at: at(900, 900),
        shift: false,
        option: false,
        control: false,
    };
    assert!(
        sent(TEXT_FORM, &outside) == b"\x1b[<0;200;50M",
        "the last column and row"
    );
}

#[test]
fn the_wheel_gives_arrow_keys_to_a_full_screen_program() {
    assert!(
        sent("\x1b[?1049h", &wheel(-2)) == b"\x1b[A\x1b[A",
        "arrows up"
    );
    assert!(sent("\x1b[?1049h", &wheel(1)) == b"\x1b[B", "arrows down");
    let application = "\x1b[?1049h\x1b[?1h";
    assert!(
        sent(application, &wheel(1)) == b"\x1bOB",
        "application arrows down"
    );
    assert!(
        sent(application, &wheel(-1)) == b"\x1bOA",
        "application arrows up"
    );
    let no_alternate_scroll = "\x1b[?1049h\x1b[?1007l";
    assert!(
        sent(no_alternate_scroll, &wheel(1)).is_empty(),
        "no arrows with mode 1007 off"
    );
    assert!(
        sent("", &wheel(1)).is_empty(),
        "nothing without the whole screen"
    );
}

#[test]
fn clean_does_what_the_table_says() {
    for (index, (text, cleaned)) in CLEANED.iter().enumerate() {
        assert!(clean(text) == *cleaned, "case {index}");
    }
}
