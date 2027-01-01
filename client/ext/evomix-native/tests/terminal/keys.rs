//! What a program gets from the keyboard, from the clipboard and from dropped files.

use nsh_core::{PasteEvent, PastedFile};
use nsh_testing::Headless;

use crate::TestResult;
use crate::window::{FIELD, Given, LABEL, Seen, USUAL, shows, start};

/// Counts what it gets, and shows the last of it with names for the signs that nobody can see.
const SHOWS_INPUT: &str = r#"printf 'ready\033[?2004h'; count=0
    while text=$(dd bs=4096 count=1 2>/dev/null | LC_ALL=C cat -vet); [ -n "$text" ]; do
        count=$((count + 1)); printf '\033[H\033[J%d %s' $count "$text"
    done"#;

/// Presses each of these keys, and compares what the program gets.
fn arrive(app: &mut Headless, keys: &[(&str, &str)]) -> Result<(), String> {
    app.until_rows("the program", shows("ready"))?;
    for (number, (keys, expected)) in keys.iter().enumerate() {
        if keys.len() == 1 {
            app.press_char(keys)?;
        } else {
            app.press_key(keys)?;
        }
        app.until_rows(keys, shows(&format!("{} {expected}", number + 1)))?;
    }
    Ok(())
}

#[test]
fn every_key_arrives_with_its_code() -> TestResult {
    let keys = [
        ("a", "a"),
        ("A", "A"),
        ("enter", "^M"),
        // A new line, as the program of this test wants it.
        ("shift+enter", "$"),
        ("alt+enter", "$"),
        ("escape", "^["),
        ("tab", "^I"),
        ("shift+tab", "^[[Z"),
        ("backspace", "^?"),
        ("up", "^[[A"),
        ("down", "^[[B"),
        ("right", "^[[C"),
        ("left", "^[[D"),
        ("home", "^[[H"),
        ("end", "^[[F"),
        ("delete", "^[[3~"),
        ("pageup", "^[[5~"),
        ("pagedown", "^[[6~"),
        ("shift+up", "^[[1;2A"),
        ("ctrl+left", "^[[1;5D"),
        ("f1", "^[OP"),
        ("f5", "^[[15~"),
        ("f12", "^[[24~"),
        ("alt+left", "^[b"),
        ("alt+right", "^[f"),
        ("alt+backspace", "^[^?"),
        ("mod+left", "^A"),
        ("mod+right", "^E"),
        ("mod+backspace", "^U"),
        ("ctrl+c", "^C"),
        ("ctrl+[", "^["),
        ("ctrl+\\", "^\\"),
        ("ctrl+]", "^]"),
        ("ctrl+shift+-", "^_"),
    ];
    arrive(&mut start(SHOWS_INPUT, USUAL)?, &keys)?;
    Ok(())
}

#[test]
fn a_program_can_have_other_codes_for_the_arrows() -> TestResult {
    let script = format!("printf '\\033[?1h'; {SHOWS_INPUT}");
    let keys = [
        ("up", "^[OA"),
        ("down", "^[OB"),
        ("right", "^[OC"),
        ("left", "^[OD"),
    ];
    arrive(&mut start(&script, USUAL)?, &keys)?;
    Ok(())
}

#[test]
fn keys_of_the_app_do_not_reach_the_program() -> TestResult {
    let mut app = start(SHOWS_INPUT, USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    for keys in ["mod+j", "mod+n", "mod+.", "mod+c"] {
        app.press_key(keys)?;
    }
    app.press_char("x")?;
    app.until_rows("only the letter", shows("1 x"))?;
    Ok(())
}

#[test]
fn only_a_terminal_with_the_keyboard_gets_keys_and_a_drop_gives_it() -> TestResult {
    let mut given = Given::new(SHOWS_INPUT);
    given.has_field = true;
    let mut app = given.open(USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    app.press(FIELD)?;
    for keys in ["shift+enter", "alt+enter", "ctrl+shift+-"] {
        app.press_key(keys)?;
    }
    app.drop_files("id:terminal", vec!["file:///c".to_owned()])?;
    app.until_rows("only the path", shows("1 ^[[200~/c^[[201~"))?;
    app.press_char("x")?;
    app.until_rows("the letter", shows("2 x"))?;
    Ok(())
}

#[test]
fn an_input_method_sends_only_what_is_finished() -> TestResult {
    let mut app = start(SHOWS_INPUT, USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    app.compose(LABEL, "n")?;
    app.compose(LABEL, "ni")?;
    app.until_rows("what is not finished", shows("readyni"))?;
    app.type_text(LABEL, "\u{4f60}")?;
    app.until_rows("one letter of three bytes", shows("1 M-dM-=M-"))?;
    Ok(())
}

#[test]
fn a_paste_has_marks_and_one_kind_of_line_break() -> TestResult {
    let mut app = start(SHOWS_INPUT, USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    let mut text = PasteEvent::default();
    text.text = "one\r\ntwo\x1b[201~".to_owned();
    app.paste(LABEL, &text)?;
    // What ends a paste early is not in the text any more.
    app.until_rows("the text", |rows| {
        let mut pairs = rows.windows(2);
        pairs.any(|pair| pair[0] == "1 ^[[200~one$" && pair[1].trim_start() == "two^[[201~")
    })?;

    let mut picture = PasteEvent::default();
    picture.files = vec![PastedFile::new("image.png", "image/png", vec![1])];
    app.paste(LABEL, &picture)?;
    app.until_rows("the paste of a picture", shows("2 ^[[200~^[[201~"))?;
    Ok(())
}

#[test]
fn dropped_files_arrive_as_paths() -> TestResult {
    let mut app = start(SHOWS_INPUT, USUAL)?;
    app.until_rows("the program", shows("ready"))?;
    let files = ["file:///tmp/a%20b.txt", "file:///c"];
    app.drop_files("id:terminal", files.map(str::to_owned).to_vec())?;
    let paths = r"1 ^[[200~/tmp/a\ b.txt /c^[[201~";
    app.until_rows("the paths", shows(paths))?;
    // An empty paste would stand for a picture on the clipboard.
    app.drop_files("id:terminal", vec!["https://a.example".to_owned()])?;
    app.press_char("x")?;
    app.until_rows("only the letter", shows("2 x"))?;
    Ok(())
}
