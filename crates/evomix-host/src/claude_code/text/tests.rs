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
