//! What a program gets from the mouse, and what the app does with it.

use nsh_core::geometry::point;
use nsh_core::prelude::*;
use nsh_core::{MouseButton, Point};
use nsh_testing::{DragOptions, Headless, TouchAction, TouchPointer};

use crate::TestResult;
use crate::window::{FIELD, Given, Seen, USUAL, shows, start};

const LAYER: &str = "id:terminal-mouse";
/// Shows everything that it gets, with names for the signs that nobody can see.
const SHOWS_INPUT: &str = r#"while text=$(dd bs=4096 count=1 2>/dev/null | LC_ALL=C cat -vet)
    [ -n "$text" ]; do printf '%s' "$text"; done"#;
/// The middle of the view is in this cell, which a program counts from 1.
const MIDDLE: &str = "41;12";

/// A program that asks for these modes, and then shows what it gets.
fn program(modes: &str) -> Result<Headless, String> {
    open(&asks_for(modes), USUAL)
}

fn asks_for(modes: &str) -> Given {
    Given::new(&format!("printf 'ready{modes}'; {SHOWS_INPUT}"))
}

fn open(given: &Given, size: (f32, f32)) -> Result<Headless, String> {
    let mut app = given.open(size)?;
    app.until_rows("the program", shows("ready"))?;
    Ok(app)
}

/// Waits until the program has got this since the beginning. Each of its codes begins with `^[`.
fn gets(app: &mut Headless, expected: &[String]) -> Result<(), String> {
    let all = format!("ready{}", expected.concat());
    let what = expected.last().cloned().unwrap_or_default();
    app.until_rows(&what, |rows| rows.concat() == all)
}

fn down(code: u32, cell: &str) -> String {
    format!("^[[<{code};{cell}M")
}

fn up(code: u32, cell: &str) -> String {
    format!("^[[<{code};{cell}m")
}

/// A point in this cell, which counts from 0. The rows end 8 points above the lower edge.
fn in_cell(column: u32, row: u32, below_its_top: f32) -> Point<Points> {
    let bottom = USUAL.1 - 8.0;
    let top = bottom - (24 - row) as f32 * 14.0;
    point(
        px(8.0 + (column as f32 + 0.5) * 6.6),
        px(top + below_its_top),
    )
}

/// Presses the left button in this place of the view, and lets it go.
fn click(app: &mut Headless, at: Point<Points>) -> Result<(), String> {
    let press = TouchAction::Down {
        target: LAYER.to_owned(),
        position: Some(at),
    };
    app.touch(&[TouchPointer::new(1, vec![press, TouchAction::Up])])
}

/// Fails while the program has the mouse: a press ends at the layer then, and not in the text,
/// where nsh selects.
fn press_the_text(app: &mut Headless) -> Result<(), String> {
    app.press("text:ready")
}

#[test]
fn a_click_arrives_in_its_cell_and_gives_the_keyboard() -> TestResult {
    let mut app = program(r"\033[?1000h\033[?1006h")?;
    click(&mut app, in_cell(10, 4, 1.0))?;
    click(&mut app, in_cell(10, 4, 13.0))?;
    // The place around the text counts as its edge.
    click(&mut app, point(px(1.0), px(1.0)))?;
    app.press_char("x")?;
    let mut expected = Vec::new();
    for cell in ["11;5", "11;5", "1;1"] {
        expected.extend([down(0, cell), up(0, cell)]);
    }
    expected.push("x".to_owned());
    gets(&mut app, &expected)?;
    Ok(())
}

#[test]
fn a_press_takes_the_keyboard_from_another_field() -> TestResult {
    let mut given = asks_for(r"\033[?1000h\033[?1006h");
    given.has_field = true;
    let mut app = open(&given, USUAL)?;
    app.press(FIELD)?;
    click(&mut app, in_cell(10, 4, 7.0))?;
    app.press_char("x")?;
    app.press(FIELD)?;
    app.right_click(LAYER)?;
    app.press_char("y")?;
    let expected = [
        down(0, "11;5"),
        up(0, "11;5"),
        "x".to_owned(),
        down(2, MIDDLE),
        up(2, MIDDLE),
        "y".to_owned(),
    ];
    gets(&mut app, &expected)?;
    Ok(())
}

#[test]
fn a_click_arrives_in_its_cell_with_larger_letters() -> TestResult {
    let mut given = asks_for(r"\033[?1000h\033[?1006h");
    given.font_scale = 1.5;
    let larger = |points: f32| 16.0 + (points - 16.0) * 1.5;
    let mut app = open(&given, (larger(USUAL.0), larger(USUAL.1)))?;
    let usual = in_cell(10, 4, 7.0);
    let scaled = |points: Points| px(8.0 + (points.0 - 8.0) * 1.5);
    click(&mut app, point(scaled(usual.x), scaled(usual.y)))?;
    gets(&mut app, &[down(0, "11;5"), up(0, "11;5")])?;
    Ok(())
}

#[test]
fn keys_that_are_held_arrive_with_the_mouse() -> TestResult {
    let mut app = program(r"\033[?1000h\033[?1006h")?;
    let mut expected = Vec::new();
    for (keys, code) in [("ctrl", 16), ("alt", 8)] {
        app.hold_keys(keys, true)?;
        app.wheel(LAYER, point(px(0.0), px(14.0)))?;
        app.hold_keys(keys, false)?;
        expected.push(down(65 + code, MIDDLE));
    }
    gets(&mut app, &expected)?;
    Ok(())
}

#[test]
fn with_command_the_mouse_belongs_to_the_app() -> TestResult {
    let mut app = program(r"\033[?1003h\033[?1006h")?;
    app.hold_keys("mod", true)?;
    app.hover(LAYER)?;
    click(&mut app, in_cell(3, 3, 7.0))?;
    app.drag(LAYER, point(px(20.0), px(0.0)), DragOptions::default())?;
    app.hold_keys("mod", false)?;
    app.press_char("x")?;
    gets(&mut app, &["x".to_owned()])?;
    Ok(())
}

#[test]
fn shift_in_the_middle_of_a_drag_does_not_end_it() -> TestResult {
    let mut app = program(r"\033[?1002h\033[?1006h")?;
    let finger = |action| TouchPointer::new(1, vec![action]);
    let position = Some(in_cell(10, 4, 7.0));
    let target = LAYER.to_owned();
    app.touch(&[finger(TouchAction::Down { target, position })])?;
    app.hold_keys("shift", true)?;
    for column in [11, 12] {
        let position = in_cell(column, 4, 7.0);
        app.touch(&[finger(TouchAction::Move { position })])?;
    }
    app.touch(&[finger(TouchAction::Up)])?;
    let expected = [
        down(0, "11;5"),
        down(36, "12;5"),
        down(36, "13;5"),
        up(4, "13;5"),
    ];
    gets(&mut app, &expected)?;
    Ok(())
}

#[test]
fn a_drag_arrives_once_for_each_cell_and_ends_at_the_edge() -> TestResult {
    let mut app = program(r"\033[?1002h\033[?1006h")?;
    let by = point(px(3.0 * 6.6), px(0.0));
    app.drag(LAYER, by, DragOptions::default())?;
    let mut expected = vec![down(0, MIDDLE)];
    // The drag has two steps.
    expected.extend(["42;12", "44;12"].map(|cell| down(32, cell)));
    expected.push(up(0, "44;12"));
    gets(&mut app, &expected)?;

    app.drag(LAYER, point(px(5000.0), px(5000.0)), DragOptions::default())?;
    app.until_rows("the end of the drag", |rows| {
        rows.concat()
            .ends_with(&format!("{}{}", down(32, "80;24"), up(0, "80;24")))
    })?;
    Ok(())
}

#[test]
fn the_other_buttons_the_wheel_and_moves_arrive() -> TestResult {
    let mut app = program(r"\033[?1003h\033[?1006h")?;
    app.hover(LAYER)?;
    app.hover(LAYER)?;
    app.right_click(LAYER)?;
    app.press_button(LAYER, None, MouseButton::Middle)?;
    app.wheel(LAYER, point(px(0.0), px(28.0)))?;
    app.wheel(LAYER, point(px(0.0), px(-14.0)))?;
    let expected = [
        down(35, MIDDLE),
        down(2, MIDDLE),
        up(2, MIDDLE),
        down(1, MIDDLE),
        up(1, MIDDLE),
        down(65, MIDDLE),
        down(65, MIDDLE),
        down(64, MIDDLE),
    ];
    gets(&mut app, &expected)?;
    Ok(())
}

#[test]
fn with_shift_the_mouse_belongs_to_the_app() -> TestResult {
    let mut app = program(r"\033[?1002h\033[?1006h")?;
    assert!(press_the_text(&mut app).is_err());
    app.hold_keys("shift", true)?;
    app.hover(LAYER)?;
    press_the_text(&mut app)?;
    app.wheel(LAYER, point(px(0.0), px(28.0)))?;
    app.hold_keys("shift", false)?;
    app.hover(LAYER)?;
    assert!(press_the_text(&mut app).is_err());
    click(&mut app, in_cell(0, 23, 7.0))?;
    gets(&mut app, &[down(0, "1;24"), up(0, "1;24")])?;
    Ok(())
}

#[test]
fn the_app_has_the_mouse_again_when_the_program_has_ended() -> TestResult {
    let script = r"printf 'ready\033[?1002h\033[?1006h'; head -c 1 > /dev/null";
    let mut app = start(script, USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    assert!(press_the_text(&mut app).is_err());
    app.press_char("x")?;
    app.until_ended()?;
    press_the_text(&mut app)?;
    Ok(())
}

#[test]
fn without_a_wish_for_the_mouse_it_belongs_to_the_app() -> TestResult {
    let mut app = program("")?;
    press_the_text(&mut app)?;
    app.right_click("id:terminal")?;
    app.press_button("id:terminal", None, MouseButton::Middle)?;
    app.wheel("id:terminal", point(px(0.0), px(28.0)))?;
    app.press_char("x")?;
    gets(&mut app, &["x".to_owned()])?;
    Ok(())
}

#[test]
fn the_wheel_is_arrow_keys_in_a_program_on_the_whole_screen() -> TestResult {
    let mut app = program(r"\033[?1049h\033[Hready")?;
    app.wheel("id:terminal", point(px(0.0), px(28.0)))?;
    app.wheel("id:terminal", point(px(0.0), px(-14.0)))?;
    let arrows = ["^[[B", "^[[B", "^[[A"].map(str::to_owned);
    gets(&mut app, &arrows)?;
    Ok(())
}
