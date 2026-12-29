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
