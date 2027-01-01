//! What a person sees in a terminal.

use evomix_native::TerminalNews;
use evomix_protocol::terminal::Input;
use nsh_core::geometry::point;
use nsh_core::platform::ColorScheme;
use nsh_core::prelude::*;
use nsh_core::{Color, PasteEvent, Size, ViewKind};
use nsh_testing::LayoutNode;

use crate::TestResult;
use crate::window::{Given, LABEL, PATIENCE, Seen, USUAL, shows, start};

/// Says the size of the terminal after each key.
const SIZES: &str =
    r"printf ready; while head -c 1 > /dev/null; do printf '\033[H\033[2J'; stty size; done";
/// The numbers from 1 to 3000, each in a line of its own.
const LINES: &str = r#"awk 'BEGIN { for (n = 1; n <= 3000; n++) printf "line %d\r\n", n }'"#;

/// After a key, 40 rows of 100 letters.
const LONG_ROWS: &str = r#"printf ready; head -c 1 > /dev/null
    awk 'BEGIN { for (n = 1; n <= 40; n++) printf "\r\nrow %02d%094d", n, 0 }'; exec cat"#;

#[test]
fn the_screen_shows_up() -> TestResult {
    let script = r"printf 'hello \033[31mred\033[0m\r\n\344\275\240 \033[1;9;4mthere'; exec cat";
    let mut app = start(script, USUAL)?;
    app.until_rows("both rows", |rows| {
        rows.starts_with(&["hello red".to_owned(), "\u{4f60} there".to_owned()])
    })?;
    Ok(())
}

#[test]
fn text_has_the_colors_of_the_app_also_when_it_becomes_dark() -> TestResult {
    let script = r"printf '\033[31mred\033[0m \033]8;;https://a.example\033\\link'; exec cat";
    let mut app = start(script, USUAL)?;
    app.until_rows("the text", shows("red link"))?;
    let red = app.screen().span_style("text:red")?;
    assert_eq!(red.color, Color(0xb02b_27ff));
    assert!(!red.decoration.underline);
    assert!(app.screen().span_style("text:link")?.decoration.underline);
    app.set_environment("dark", |environment| {
        environment.color_scheme = ColorScheme::Dark;
    })?;
    app.wait_until("the other red", PATIENCE, |screen| {
        let red = screen.span_style("text:red");
        red.is_ok_and(|red| red.color == Color(0xfd74_68ff))
    })?;
    Ok(())
}

#[test]
fn a_change_shows_up() -> TestResult {
    let script = r"printf 'press a key'; head -c 1 > /dev/null; printf '\r\nthank you'; exec cat";
    let mut app = start(script, USUAL)?;
    app.until_rows("the question", shows("press a key"))?;
    app.press_char("x")?;
    app.until_rows("the answer", shows("thank you"))?;
    Ok(())
}

#[test]
fn what_somebody_types_as_soon_as_the_view_is_there_arrives() -> TestResult {
    let mut given = Given::new("printf ready; exec cat");
    given.comes_later = true;
    let mut app = given.open(USUAL)?;
    app.wait_until("the view", PATIENCE, |screen| screen.count(LABEL) == Ok(1))?;
    for letter in ["a", "b", "c"] {
        app.press_char(letter)?;
    }
    app.until_rows("all letters", shows("readyabc"))?;
    Ok(())
}

#[test]
fn it_tells_that_typed_text_waits_and_when_it_is_through() -> TestResult {
    let given = Given::new("printf ready; exec cat");
    let mut app = given.open(USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let writing = runtime.block_on(given.terminal.take());
    app.press_char("x")?;
    let [waits, through] = [true, false].map(TerminalNews::TextWaits);
    let expected = [TerminalNews::Drawn, waits, through];
    app.wait_until("the news", PATIENCE, |_| given.news() == expected[..2])?;
    drop(writing);
    app.wait_until("the end of it", PATIENCE, |_| given.news() == expected)?;
    app.until_rows("the letter", shows("readyx"))?;
    Ok(())
}

#[test]
fn a_text_that_is_too_long_is_refused_as_a_whole() -> TestResult {
    let given = Given::new("printf ready; exec cat");
    let mut app = given.open(USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    let mut text = PasteEvent::default();
    text.text = "x".repeat(1_048_577);
    app.paste(LABEL, &text)?;
    app.wait_until("the news", PATIENCE, |_| {
        given.news() == [TerminalNews::Drawn, TerminalNews::Full]
    })?;
    app.press_char("y")?;
    app.until_rows("only the letter", shows("readyy"))?;
    Ok(())
}

#[test]
fn a_program_hears_about_the_size_of_the_view() -> TestResult {
    let mut app = start(SIZES, USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    app.press_char("x")?;
    app.until_rows("the first size", shows("24 80"))?;
    app.set_viewport(Size::new(px(16.0 + 120.5 * 6.6), px(16.0 + 30.5 * 14.0)))?;
    // The program has the new size a moment after the change of the window.
    for _ in 0..100 {
        app.press_char("x")?;
        app.wait(std::time::Duration::from_millis(50))?;
        if shows("30 120")(&app.rows()) {
            return Ok(());
        }
    }
    Err(format!("it still has {:?}", app.rows()).into())
}

#[test]
fn a_view_that_is_smaller_than_the_terminal_shows_its_end() -> TestResult {
    let given = Given::new(LONG_ROWS);
    let larger = given.terminal.open();
    let mut app = given.open(USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    larger.resize(100, 40);
    app.until_rows("more rows", |rows| !shows("ready")(rows))?;
    larger.input(Input::Keys("x".to_owned()))?;
    let row = |number| format!("row {number:02}{:094}", 0);
    app.until_rows("the last row", shows(&row(40)))?;

    let rows = app.rows();
    assert!((24..=25).contains(&rows.len()), "{} rows", rows.len());
    for (number, text) in (1..=40).rev().zip(rows.iter().rev()) {
        assert_eq!(*text, row(number));
    }
    let nodes = app.screen().layout_nodes();
    let is_last = |node: &&LayoutNode| {
        node.text
            .as_ref()
            .is_some_and(|text| text.text.text == row(40))
    };
    let last = nodes.iter().find(is_last).ok_or("one text for each row")?;
    assert_eq!(last.bounds.origin.x, px(8.0), "the beginning can be read");
    Ok(())
}

#[test]
fn a_smaller_window_while_somebody_has_scrolled_up_mixes_nothing() -> TestResult {
    let mut app = start(&format!("{LINES}; exec cat"), USUAL)?;
    app.until_rows("the end", shows("line 3000"))?;
    app.wheel("id:terminal", point(px(0.0), px(-1400.0)))?;
    app.until_rows("lines above", |rows| {
        !shows("line 3000")(rows) && rows.len() > 20
    })?;
    numbers_follow_each_other(&app.rows())?;
    app.set_viewport(Size::new(px(16.0 + 60.5 * 6.6), px(16.0 + 10.5 * 14.0)))?;
    for _ in 0..30 {
        app.wait(std::time::Duration::from_millis(20))?;
        numbers_follow_each_other(&app.rows())?;
    }
    app.press_char("x")?;
    app.until_rows("the end again", |rows| {
        rows.ends_with(&["line 3000".to_owned(), "x".to_owned()])
    })?;
    Ok(())
}

#[test]
fn new_lines_leave_what_somebody_reads_in_its_place() -> TestResult {
    let more = LINES.replace("n = 1; n <= 3000", "n = 3001; n <= 3500");
    let given = Given::new(&format!("{LINES}; head -c 1 > /dev/null; {more}; exec cat"));
    let other = given.terminal.open();
    let mut app = given.open(USUAL)?;
    app.until_rows("the end", shows("line 3000"))?;
    app.wheel("id:terminal", point(px(0.0), px(-1400.0)))?;
    app.until_rows("lines above", |rows| {
        !shows("line 3000")(rows) && rows.len() > 20
    })?;
    let before = app.rows();
    other.input(Input::Keys("x".to_owned()))?;
    // The screen has the last 23 of the new lines.
    app.wait_until("the new lines", PATIENCE, |_| {
        let above = other.above(0..u64::MAX);
        let last = above.last().and_then(|(_, line)| line.runs.first());
        last.is_some_and(|run| run.text == "line 3477")
    })?;
    for _ in 0..30 {
        app.wait(std::time::Duration::from_millis(20))?;
        assert_eq!(app.rows(), before);
    }
    app.press_char("y")?;
    app.until_rows("the end again", |rows| {
        rows.ends_with(&["line 3500".to_owned(), "y".to_owned()])
    })?;
    Ok(())
}

fn numbers_follow_each_other(rows: &[String]) -> Result<(), String> {
    let mut numbers = Vec::new();
    for row in rows.iter().filter(|row| !row.is_empty()) {
        let number = row
            .strip_prefix("line ")
            .and_then(|number| number.parse::<u32>().ok());
        numbers.push(number.ok_or_else(|| format!("{row:?} in {rows:?}"))?);
    }
    let is_next = |pair: &[u32]| pair[1] == pair[0] + 1;
    if numbers.len() > 5 && numbers.windows(2).all(is_next) {
        return Ok(());
    }
    Err(format!("these do not follow each other: {rows:?}"))
}

#[test]
fn the_last_screen_is_gray_and_takes_no_keys() -> TestResult {
    let mut app = start(r"printf 'the end'; head -c 1 > /dev/null", USUAL)?;
    app.until_rows("the text", shows("the end"))?;
    let style = app.screen().view_style("id:terminal")?;
    assert!(style.is_some_and(|style| style.opacity == 1.0_f32));
    app.press_char("x")?;
    app.until_ended()?;
    app.press_char("y")?;
    app.wait(std::time::Duration::from_millis(50))?;
    assert!(shows("the end")(&app.rows()), "{:?}", app.rows());
    assert_eq!(app.screen().count("id:terminal-cursor")?, 0);
    Ok(())
}

#[test]
fn voiceover_reads_rows_and_the_name_of_the_input() -> TestResult {
    let mut app = start(r"printf 'one\r\ntwo words'; exec cat", USUAL)?;
    app.until_rows("the text", shows("two words"))?;
    assert_eq!(app.screen().count(LABEL)?, 1);
    for row in ["one", "two words"] {
        let nodes = app.screen().layout_nodes();
        let is_row = |text: &str| text == row;
        let texts = nodes.iter().filter_map(|node| node.text.as_ref());
        let found = texts.filter(|text| is_row(text.text.text.as_str())).count();
        assert_eq!(found, 1, "{row} is one text");
    }
    let nodes = app.screen().layout_nodes();
    assert_eq!(
        nodes
            .iter()
            .filter(|node| node.kind == ViewKind::Input)
            .count(),
        1
    );
    Ok(())
}
