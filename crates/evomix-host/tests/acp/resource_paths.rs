use agent_client_protocol::v1::schema::{ContentBlock, ResourceLink};
use evomix_host::acp::turn::format_prompt_text;

fn link_text(uri: &str) -> String {
    format_prompt_text(&[ContentBlock::ResourceLink(ResourceLink::new("note", uri))])
}

#[test]
fn file_uri_spaces_and_utf8_escapes_decode_to_plain_path() {
    assert_eq!(link_text("file:///tmp/my%20notes.md"), "/tmp/my notes.md");
    assert_eq!(
        link_text("file:///tmp/%E4%B8%AD%E6%96%87.md"),
        "/tmp/\u{4e2d}\u{6587}.md"
    );
    assert_eq!(link_text("file:///tmp/c%23.md"), "/tmp/c#.md");
}

#[test]
fn malformed_escapes_and_invalid_utf8_keep_the_text_as_written() {
    assert_eq!(link_text("file:///tmp/%ZZ.md"), "/tmp/%ZZ.md");
    assert_eq!(link_text("file:///tmp/a%2"), "/tmp/a%2");
    assert_eq!(link_text("file:///tmp/%FF.md"), "/tmp/%FF.md");
}

#[test]
fn localhost_authority_is_dropped_from_file_uris() {
    assert_eq!(link_text("file://localhost/tmp/a.md"), "/tmp/a.md");
}

#[test]
fn query_and_fragment_are_dropped_from_file_uris() {
    assert_eq!(link_text("file:///tmp/a.md?line=3#top"), "/tmp/a.md");
}

#[test]
fn uris_without_file_scheme_pass_through_unchanged() {
    assert_eq!(link_text("/tmp/a%20b.md"), "/tmp/a%20b.md");
    assert_eq!(
        link_text("https://example.com/a%20b"),
        "https://example.com/a%20b"
    );
}

#[test]
fn a_path_that_would_mention_another_file_becomes_an_address() {
    assert_eq!(
        link_text("file:///Users/ada/x%20@~/secret.txt"),
        "file:///Users/ada/x %40~/secret.txt"
    );
    assert_eq!(
        link_text("file:///Users/ada/100%25%20%40a%40b"),
        "file:///Users/ada/100%25 %40a%40b",
        "an address needs its % encoded, too"
    );
    assert_eq!(
        link_text("file://@home/a.txt"),
        "file://@home/a.txt",
        "a non-empty authority names another computer, so it is no path"
    );
    assert_eq!(link_text("notes @~/secret.txt"), "notes %40~/secret.txt");
}

#[test]
fn every_kind_of_white_space_before_an_at_sign_counts() {
    for space in ["\u{a0}", "\u{202f}", "\u{3000}", "\u{2028}", "\u{feff}"] {
        let uri = format!("file:///tmp/x{space}@a");
        assert_eq!(link_text(&uri), format!("file:///tmp/x{space}%40a"));
    }
    assert_eq!(
        link_text("file:///tmp/x%20\u{200b}@a"),
        "file:///tmp/x \u{200b}%40a",
        "Claude Code removes the invisible character, and then the blank stands before the @"
    );
}

#[test]
fn an_at_sign_behind_a_visible_character_stays_in_the_path() {
    for path in [
        "/tmp/logo@2x.png",
        "/tmp/node_modules/@types/node",
        "/tmp/my files/a (@b",
        "/tmp/a-@b",
    ] {
        assert_eq!(link_text(&format!("file://{path}")), path);
    }
}

#[test]
fn other_spellings_of_file_uris_work_like_file_urls() {
    assert_eq!(link_text("file:/tmp/my%20notes.md"), "/tmp/my notes.md");
    assert_eq!(link_text("FILE:///tmp/my%20notes.md"), "/tmp/my notes.md");
    assert_eq!(link_text("File:/tmp/a.md"), "/tmp/a.md");
    assert_eq!(link_text("file://LOCALHOST/tmp/a.md"), "/tmp/a.md");
    assert_eq!(link_text("file://127.0.0.1/tmp/a.md"), "/tmp/a.md");
    assert_eq!(link_text("file://[::1]/tmp/a.md"), "/tmp/a.md");
    assert_eq!(
        link_text("FILE:///tmp/x%20@~/secret.txt"),
        "file:///tmp/x %40~/secret.txt"
    );
    assert_eq!(
        link_text("file:/tmp/x%20@~/secret.txt"),
        "file:///tmp/x %40~/secret.txt"
    );
    assert_eq!(
        link_text("file://otherhost/tmp/a.md"),
        "file://otherhost/tmp/a.md"
    );
}
