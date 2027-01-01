//! Links in a terminal, which only a click with Command opens.

use evomix_native::TerminalNews;
use nsh_core::geometry::point;
use nsh_core::prelude::*;
use nsh_testing::Headless;

use crate::TestResult;
use crate::window::{FIELD, Given, PATIENCE, Seen, USUAL, shows, start};

const TERMINAL: &str = "id:terminal";
const LINK: &str = "id:terminal-link";
/// The address of this sign is its number.
const LINKS: &str = r#"awk 'BEGIN { for (n = 1; n <= 200; n++)
    printf "\033]8;;https://a.example/%d\033\\%-80s\033]8;;\033\\\r\n", n, "link " n }'"#;

/// A program that shows the word `here` with a link behind it in the middle of the view, which is
/// in the row 12 and the column 41, and takes the word away after a key.
fn link_to(address: &str, modes: &str) -> Given {
    let script = format!(
        r"printf '{modes}\033[12;34Hlook \033]8;;{address}\033\\here\033]8;;\033\\ now'
        head -c 1 > /dev/null; printf '\033[H\033[L'; exec cat"
    );
    Given::new(&script)
}

fn open(given: &Given) -> Result<Headless, String> {
    let mut app = given.open(USUAL)?;
    let row = format!("{:33}look here now", "");
    app.until_rows("the link", shows(&row))?;
    Ok(app)
}

/// Comes to the middle of the view with Command held, or without it.
fn hover(app: &mut Headless, with_command: bool) -> Result<(), String> {
    app.hold_keys("mod", with_command)?;
    app.hover(TERMINAL)
}

fn has_link(app: &Headless) -> Result<bool, String> {
    Ok(app.screen().count(LINK)? == 1)
}

#[test]
fn a_link_opens_only_with_command_and_says_before_where_it_leads() -> TestResult {
    let mut app = open(&link_to("https://a.example/b?c=d", ""))?;
    hover(&mut app, false)?;
    assert!(!has_link(&app)?, "without Command");
    app.press(TERMINAL)?;
    assert!(app.screen().opened_urls().is_empty());

    hover(&mut app, true)?;
    assert_eq!(app.screen().count("text:https://a.example/b?c=d")?, 1);
    let layer = app.screen().layout(LINK)?.ok_or("no layer")?;
    let (at, size) = (layer.bounds.origin, layer.bounds.size);
    let word = [8.0 + 38.0 * 6.6, 8.0 + 11.5 * 14.0, 4.0 * 6.6, 14.0];
    for (found, expected) in [at.x.0, at.y.0, size.width.0, size.height.0]
        .into_iter()
        .zip(word)
    {
        // The layout has whole points.
        assert!((found - expected).abs() <= 1.0, "{:?}", layer.bounds);
    }
    assert!(app.screen().opened_urls().is_empty());
    app.press(LINK)?;
    assert_eq!(app.screen().opened_urls(), ["https://a.example/b?c=d"]);

    hover(&mut app, false)?;
    assert!(!has_link(&app)?, "Command is up again");
    Ok(())
}

#[test]
fn the_hint_goes_away_with_the_pointer_and_when_another_app_is_used() -> TestResult {
    let mut given = link_to("https://a.example", "");
    given.has_field = true;
    let mut app = open(&given)?;
    hover(&mut app, true)?;
    assert!(has_link(&app)?);
    app.hover(FIELD)?;
    assert!(!has_link(&app)?, "the pointer is elsewhere");
    hover(&mut app, true)?;
    assert!(has_link(&app)?);
    app.set_environment("another app", |environment| {
        if let Some(window) = &mut environment.window_state {
            window.focused = false;
        }
    })?;
    assert!(!has_link(&app)?, "nobody says when Command goes up");
    Ok(())
}

#[test]
fn a_long_address_is_shown_with_a_gap() -> TestResult {
    let address = format!("https://a.example/{}", "x".repeat(400));
    let mut app = open(&link_to(&address, ""))?;
    hover(&mut app, true)?;
    let (begin, end) = ("x".repeat(90), "x".repeat(91));
    let shown = format!("text:https://a.example/{begin}\u{2026}{end}");
    assert_eq!(app.screen().count(&shown)?, 1);
    app.press(LINK)?;
    assert_eq!(app.screen().opened_urls(), [address]);
    Ok(())
}

#[test]
fn other_schemes_never_open() -> TestResult {
    for address in ["file:///etc/passwd", "javascript:alert(1)"] {
        let mut app = open(&link_to(address, ""))?;
        hover(&mut app, true)?;
        assert!(!has_link(&app)?, "{address}");
    }
    Ok(())
}

#[test]
fn it_tells_when_no_app_opens_a_link() -> TestResult {
    let given = link_to("https://a.example/b", "");
    let mut app = open(&given)?;
    app.fail_open_urls("https://a.example/*")?;
    hover(&mut app, true)?;
    app.press(LINK)?;
    let not_opened = TerminalNews::NotOpened("https://a.example/b".to_owned());
    let expected = [TerminalNews::Drawn, not_opened];
    app.wait_until("the news", PATIENCE, |_| given.news() == expected)?;
    Ok(())
}

#[test]
fn a_link_that_moves_away_does_not_open_any_more() -> TestResult {
    let mut app = open(&link_to("https://a.example", ""))?;
    hover(&mut app, true)?;
    assert!(has_link(&app)?);
    app.press_char("x")?;
    app.until_rows("the new line", |rows| rows[11].is_empty())?;
    assert!(!has_link(&app)?);
    Ok(())
}

#[test]
fn a_program_with_the_mouse_gets_no_click_on_a_link() -> TestResult {
    let mut app = open(&link_to("https://a.example", r"\033[?1000h"))?;
    hover(&mut app, true)?;
    app.press(LINK)?;
    assert_eq!(app.screen().opened_urls(), ["https://a.example/"]);
    app.wait(std::time::Duration::from_millis(200))?;
    assert!(!app.rows()[11].is_empty(), "the program got something");
    Ok(())
}

#[test]
fn links_above_the_screen_open_as_well() -> TestResult {
    let mut app = start(&format!("{LINKS}; exec cat"), USUAL)?;
    app.until_rows("the end", |rows| {
        rows.iter().any(|row| row.trim_end() == "link 200")
    })?;
    app.wheel(TERMINAL, point(px(0.0), px(-1003.0)))?;
    hover(&mut app, true)?;
    for lines in [0, 1] {
        // The pointer stays where it is, and another line comes there.
        app.wheel(TERMINAL, point(px(0.0), px(-14.0 * lines as f32)))?;
        let middle = USUAL.1 / 2.0;
        let nodes = app.screen().layout_nodes();
        let row = nodes.iter().find(|node| {
            let (top, height) = (node.bounds.origin.y.0, node.bounds.size.height.0);
            node.text.is_some() && (top..top + height).contains(&middle)
        });
        let text = row.and_then(|row| row.text.as_ref()).ok_or("no row")?;
        let number = text.text.text.trim_start_matches("link ").trim_end();
        app.press(LINK)?;
        let opened = app.screen().opened_urls().last().cloned();
        assert_eq!(opened, Some(format!("https://a.example/{number}")));
    }
    Ok(())
}
