use agent_client_protocol::v1::schema::{ContentBlock, TextContent};

use super::*;
use crate::acp::driver::DriverErrorKind;

fn cleaned(raw: &str) -> Option<String> {
    CleanedText::new(raw).ok().map(|text| text.0)
}

fn refused(raw: &str) -> bool {
    matches!(CleanedText::new(raw), Err(error) if error.kind == DriverErrorKind::InvalidParams)
}

fn sent(raw: &str) -> CleanedText {
    match CleanedText::new(raw) {
        Ok(text) => text,
        Err(error) => panic!("{raw:?} was refused: {error}"),
    }
}

#[test]
fn newlines_come_in_one_form_and_control_characters_go() {
    let raw = "a\r\nb\rc\u{85}d\te\x00f\x07g\x1b[201~h\x7fi\u{9b}j";
    assert_eq!(cleaned(raw).as_deref(), Some("a\nb\nc\nd\tefg[201~hij"));
}

#[test]
fn the_paste_markers_cannot_survive_cleaning() {
    let Some(text) = cleaned("x\x1b[201~y\x1b[200~z") else {
        panic!("the text was refused");
    };
    assert_eq!(text, "x[201~y[200~z");
    assert!(!text.contains('\x1b'));
}

#[test]
fn the_direction_marks_are_taken_out() {
    let raw = "\u{061C}a\u{200E}b\u{200F}c\u{202A}d\u{202E}e\u{2066}f\u{2069}g";
    assert_eq!(cleaned(raw).as_deref(), Some("abcdefg"));
}

#[test]
fn zero_width_spaces_the_bom_and_tags_stay() {
    let raw = "\u{200B}a\u{FEFF}b\u{E0041}c\u{200D}\u{200C}d";
    assert_eq!(cleaned(raw).as_deref(), Some(raw));
}

#[test]
fn the_joiners_of_scripts_and_emoji_stay() {
    let raw = "\u{646}\u{645}\u{6cc}\u{200C}\u{62e} \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(cleaned(raw).as_deref(), Some(raw));
}

#[test]
fn text_is_cleaned_as_in_the_terminal() {
    for (index, &(raw, expected)) in crate::terminal::input::CLEANED.iter().enumerate() {
        assert!(cleaned(raw).as_deref() == Some(expected), "text {index}");
    }
}

#[test]
fn a_message_with_nothing_to_see_is_refused() {
    for raw in [
        "",
        "\u{200B}\u{FEFF}",
        "\x00\x07\x1b",
        "\u{202E}\u{2066}",
        "  ",
        "\u{200B} \u{FEFF}\t\n",
        "\u{00A0}\u{3000}",
        "\u{200D}",
    ] {
        assert!(refused(raw), "{raw:?}");
    }
    for raw in ["\u{200B}a", "\u{FEFF}1", "a"] {
        assert!(!refused(raw), "{raw:?}");
    }
}

#[test]
fn a_shell_command_is_refused_only_as_the_very_first_character() {
    for raw in [
        "!ls",
        "!",
        "!echo hi\n",
        "\u{200B}!ls",
        "\u{FEFF}!ls",
        "\u{200B}\u{FEFF}!ls",
        "!\u{200B}ls",
    ] {
        assert!(refused(raw), "{raw:?}");
    }
    for raw in [
        " !ls",
        "\t!ls",
        "\n!ls",
        "\u{a0}!ls",
        "\u{3000}!ls",
        "say !hello",
        "\u{200B} !ls",
    ] {
        assert!(!refused(raw), "{raw:?}");
        assert!(cleaned(raw).is_some(), "{raw:?}");
    }
}

#[test]
fn a_slash_command_or_a_lone_slash_is_refused() {
    for raw in [
        "/",
        "/ ",
        " /",
        "\u{a0}/",
        "/status",
        " /status",
        "\u{a0}/status",
        "\t/status",
        "/status\u{3000}now",
        "/status now",
        "/clear\nmore",
        "/status\n",
        "/status\r\n",
        "\u{200B}/status",
        "\u{FEFF}/status",
        " \u{200B}/status",
        "\u{200B} /status",
        "\u{200B}/",
        "/status\u{200B}",
        "/sta\u{200D}tus",
        "/\u{200B}",
        "/a:b-c_1",
        "  /  ",
    ] {
        assert!(refused(raw), "{raw:?}");
    }
    for raw in [
        "/usr/bin/env",
        "/etc/hosts",
        "see /status",
        "see /status\u{200B}",
        "@src/main.rs",
        "\u{200B}/usr/bin/env",
        "/ is the root",
        "/ 2 apples",
        "/\tplease",
    ] {
        assert!(!refused(raw), "{raw:?}");
    }
}

#[test]
fn the_blocks_are_joined_and_cleaned() {
    let blocks = vec![
        ContentBlock::Text(TextContent::new("first\u{200B}")),
        ContentBlock::Text(TextContent::new("second")),
    ];
    let text = CleanedText::from_blocks(&blocks);
    assert_eq!(
        text.map(|text| text.0),
        Ok("first\u{200B}\nsecond".to_owned())
    );
}

#[test]
fn a_sent_message_is_recognized_after_claude_code_changes_it() {
    let wrapped = "\n\n<pasted_content id=\"a1b2\">\nhello\n</pasted_content id=\"a1b2\">\n";
    assert!(same_message(&sent("a\tb"), "a    b"));
    assert!(same_message(&sent("hello"), "hello   \n"));
    assert!(same_message(&sent("caf\u{e9}"), "cafe\u{301}"));
    assert!(same_message(&sent("hello"), wrapped));
    assert!(same_message(&sent("hello"), "\u{200B}hello\u{FEFF}"));
    assert!(same_message(
        &sent("hello\x1b[201~world"),
        "hello\x1b[201~world"
    ));
    assert!(!same_message(&sent("hello"), "hello world"));
    assert!(!same_message(&sent("hello"), "other"));
}

#[test]
fn a_message_whose_pictures_stand_in_front_is_recognized() {
    let photo = "what is this\n/work/photo.jpg";
    assert!(same_message(&sent(photo), "[Image #1]what is this"));
    assert!(same_message(&sent(photo), "[Image #1] what is this"));
    assert!(same_message(&sent(photo), "[Image #1]\nwhat is this\n"));
    assert!(same_message(&sent(photo), "  [Image #12]what is this"));
    let two = "what is this\n/work/photo.jpg\n/work/noise.png";
    assert!(same_message(
        &sent(two),
        "[Image #1] [Image #2] what is this"
    ));
    assert!(same_message(&sent(two), "[Image #1][Image #2]what is this"));
    let quoted = "\"/work/a.png\" \"/work/photo.jpg\"";
    assert!(same_message(&sent(quoted), "[Image #1] [Image #2]"));
    let spaced = "/work/a.png /work/photo.jpg";
    assert!(same_message(&sent(spaced), "[Image #1] [Image #2]"));
    let screenshot = "what is this\n/work/Screenshot 2026-12-30 at 4.40.01\u{202f}PM.png";
    assert!(same_message(&sent(screenshot), "[Image #1] what is this"));
    let space = "what is this\n/work/my photo.jpg";
    assert!(same_message(&sent(space), "[Image #1] what is this"));
    let space_quoted = "what is this\n\"/work/my photo.jpg\"";
    assert!(same_message(&sent(space_quoted), "[Image #1] what is this"));
    assert!(same_message(&sent("/work/photo.png"), "[Image #1]"));
    let words = "words of a long message. ".repeat(260);
    let long = format!("{words}\n/work/photo.jpg\nand the end");
    let wrapped = format!(
        "[Image #1] \n\n<pasted_content id=\"ad8c\">\n{words}and the end\n</pasted_content id=\"ad8c\">\n"
    );
    assert!(same_message(&sent(&long), &wrapped));
}

#[test]
fn every_picture_extension_counts_in_any_case() {
    for name in [
        "a.png", "a.jpg", "a.jpeg", "a.gif", "a.webp", "a.PNG", "a.JpEg", "a.WebP",
    ] {
        let photo = format!("what is this\n/tmp/{name}");
        assert!(
            same_message(&sent(&photo), "[Image #1] what is this"),
            "{name}"
        );
    }
}

#[test]
fn marks_without_a_picture_missing_or_with_other_words_are_not_ours() {
    assert!(!same_message(
        &sent("what is this"),
        "[Image #1]what is this"
    ));
    assert!(!same_message(
        &sent("what is this\n/work/notes.txt"),
        "[Image #1] what is this"
    ));
    assert!(!same_message(
        &sent("what is this\n/work/photo.jpg"),
        "[Image #1] something else"
    ));
    assert!(!same_message(
        &sent("what is this\n/work/photo.jpg"),
        "[Image #1] what is this and more"
    ));
    assert!(!same_message(
        &sent("what is this\n/work/photo.jpg"),
        "look [Image #1]what is this"
    ));
    assert!(!same_message(
        &sent("Analyze this image: /work/a.png"),
        "[Image #1] Analyze this image: /work/a.png"
    ));
    assert!(!same_message(&sent("hello"), "[Image #1]"));
    assert!(!same_message(&sent("hello"), "check the build"));
    assert!(!same_message(
        &sent("hello\n/work/photo.jpg"),
        "<task-notification>\nhello\n</task-notification>"
    ));
}

#[test]
fn the_words_after_the_marks_must_stand_in_the_sent_order() {
    assert!(same_message(
        &sent("first\n/work/photo.jpg\nsecond"),
        "[Image #1] first second"
    ));
    assert!(!same_message(
        &sent("first\n/work/photo.jpg\nsecond"),
        "[Image #1] second first"
    ));
    assert!(same_message(
        &sent("compare\n/work/a.png\n/work/photo.jpg\ndone"),
        "[Image #1] [Image #2] compare done"
    ));
}
