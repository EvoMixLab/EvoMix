//! The wrapper that Claude Code puts around a large pasted text.

use crate::claude_pty::pasted::unwrap_pasted;

fn wrap(id: &str, text: &str) -> String {
    format!("\n\n<pasted_content id=\"{id}\">\n{text}\n</pasted_content id=\"{id}\">\n")
}

#[test]
fn the_wrapper_is_taken_off_and_the_text_stays_as_it_was() {
    let original = "line one\n\nline three with é and 😀\n  indented";
    let wrapped = wrap("a1b2", original);

    assert_eq!(wrapped.chars().count() - original.chars().count(), 58);
    assert_eq!(unwrap_pasted(&wrapped), original);
}

#[test]
fn text_without_the_wrapper_stays_as_it_is() {
    for text in [
        "plain text",
        "",
        "\n\n<pasted_content id=\"a1b2\">\nonly a start",
        "x\n</pasted_content id=\"a1b2\">\n",
    ] {
        assert_eq!(unwrap_pasted(text), text, "{text:?}");
    }
}

#[test]
fn only_a_wrapper_with_matching_hex_ids_is_taken_off() {
    let mismatched = "\n\n<pasted_content id=\"a1b2\">\ntext\n</pasted_content id=\"c3d4\">\n";
    assert_eq!(unwrap_pasted(mismatched), mismatched);
    for id in ["", "zzzz"] {
        let wrapped = wrap(id, "text");
        assert_eq!(unwrap_pasted(&wrapped), wrapped, "{id:?}");
    }
    for id in ["a1b", "A1B2", "a1b2c"] {
        assert_eq!(unwrap_pasted(&wrap(id, "text")), "text", "{id:?}");
    }
}

#[test]
fn only_the_outer_wrapper_is_taken_off() {
    let original = "before\n</pasted_content id=\"a1b2\">\nafter";
    let wrapped = wrap("a1b2", original);

    assert_eq!(unwrap_pasted(&wrapped), original);
}

#[test]
fn an_empty_paste_is_unwrapped_to_nothing() {
    assert_eq!(unwrap_pasted(&wrap("0f9e", "")), "");
}

#[test]
fn a_wrapped_text_with_characters_outside_ascii_is_taken_off() {
    let original = "café €5 — naïve 😀";
    assert_eq!(unwrap_pasted(&wrap("a1b2", original)), original);
}

#[test]
fn a_damaged_closing_tag_leaves_the_text_as_it_is() {
    let original = "café €5 — naïve 😀";
    let wrong_id =
        format!("\n\n<pasted_content id=\"a1b2\">\n{original}\n</pasted_content id=\"c3d4\">\n");
    assert_eq!(unwrap_pasted(&wrong_id), wrong_id);
    let no_end = format!("\n\n<pasted_content id=\"a1b2\">\n{original}");
    assert_eq!(unwrap_pasted(&no_end), no_end);
    // The end of the text is cut inside a character: no byte offset may split it.
    let cut = format!("\n\n<pasted_content id=\"a1b2\">\n{}", "€".repeat(16));
    assert_eq!(unwrap_pasted(&cut), cut);
    let cut_short = "\n\n<pasted_content id=\"a1b2\">\ncafé";
    assert_eq!(unwrap_pasted(cut_short), cut_short);
}

#[test]
fn a_paste_with_text_around_it_keeps_both_and_the_newlines() {
    let text = "look at this\n\n<pasted_content id=\"a1b2\">\nline one\nline two\n</pasted_content id=\"a1b2\">\n\nplease explain";
    assert_eq!(
        unwrap_pasted(text),
        "look at this\n\nline one\nline two\n\nplease explain"
    );
}

#[test]
fn two_pastes_in_one_text_are_both_taken_off() {
    let text = format!("a{}b{}c", wrap("a1b2", "one"), wrap("c3d4", "two"));
    assert_eq!(unwrap_pasted(&text), "a\n\none\nb\n\ntwo\nc");
}

#[test]
fn a_wrapper_inside_the_pasted_text_is_left_alone() {
    let original = "code\n\n<pasted_content id=\"c3d4\">\nx\n</pasted_content id=\"c3d4\">\n";
    assert_eq!(unwrap_pasted(&wrap("a1b2", original)), original);
}

#[test]
fn two_pastes_with_nothing_between_them_keep_the_newlines_between() {
    let text = format!("{}{}", wrap("a1b2", "A"), wrap("c3d4", "B"));
    assert_eq!(unwrap_pasted(&text), "A\n\n\nB");
}

#[test]
fn two_pastes_with_one_id_are_each_taken_off() {
    let text = "A\n\n<pasted_content id=\"a1b2\">\nfirst\n</pasted_content id=\"a1b2\">\n\nmid\n\n<pasted_content id=\"a1b2\">\nsecond\n</pasted_content id=\"a1b2\">\n\nB";
    assert_eq!(unwrap_pasted(text), "A\n\nfirst\n\nmid\n\nsecond\n\nB");
}

#[test]
fn a_wrapper_inside_the_pasted_text_with_the_same_id_stays() {
    let original = "<pasted_content id=\"a1b2\">\ninner\n</pasted_content id=\"a1b2\">";
    assert_eq!(unwrap_pasted(&wrap("a1b2", original)), original);
}

#[test]
fn text_before_a_paste_keeps_its_newlines_and_the_paste_loses_its_trailing_one() {
    let text = "Hello\n\n<pasted_content id=\"a1b2\">\nX\n</pasted_content id=\"a1b2\">\n";
    assert_eq!(unwrap_pasted(text), "Hello\n\nX");
}

#[test]
fn text_after_a_paste_keeps_its_newline_and_the_paste_loses_its_leading_ones() {
    let text = "\n\n<pasted_content id=\"a1b2\">\nX\n</pasted_content id=\"a1b2\">\nafter";
    assert_eq!(unwrap_pasted(text), "X\nafter");
}
