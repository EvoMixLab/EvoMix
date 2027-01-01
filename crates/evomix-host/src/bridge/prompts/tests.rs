use super::text_of;
use crate::Part;

#[test]
fn a_path_with_a_mention_goes_as_its_address() {
    let paths = [
        (
            "/Users/ada/x @~/secret.txt",
            "file:///Users/ada/x %40~/secret.txt",
        ),
        ("/Users/ada/Work @acme/", "file:///Users/ada/Work %40acme/"),
        ("/a \"b\" @c.txt", "file:///a \"b\" %40c.txt"),
        ("/a @b @c", "file:///a %40b %40c"),
        ("/a %41 @b", "file:///a %2541 %40b"),
    ];
    for (path, address) in paths {
        assert_eq!(text_of(&[Part::File(path.to_owned())]), address, "{path:?}");
    }
}

#[test]
fn a_blank_after_a_backslash_or_in_quotation_marks_makes_an_address() {
    let paths = [
        (r"/x/a\ @b", r"file:///x/a\ %40b"),
        (r"/x/a\ @b/", r"file:///x/a\ %40b/"),
        (r#"/x/"a @b""#, r#"file:///x/"a %40b""#),
        (r#"/x/"a @b"/"#, r#"file:///x/"a %40b"/"#),
    ];
    for (path, address) in paths {
        assert_eq!(text_of(&[Part::File(path.to_owned())]), address, "{path:?}");
    }
}

#[test]
fn a_quotation_mark_or_a_backslash_right_before_the_at_sign_stays_plain() {
    for path in [r#"/x/a"@b"#, r"/x/a\@b", r#"/x/Work"@acme/"#] {
        assert_eq!(text_of(&[Part::File(path.to_owned())]), path, "{path:?}");
    }
}

#[test]
fn a_picture_with_a_mention_goes_as_its_address_too() {
    let input = [Part::Picture("/Users/ada/Photos @2024/a.png".to_owned())];
    assert_eq!(text_of(&input), "file:///Users/ada/Photos %402024/a.png");
}

#[test]
fn a_path_without_a_mention_goes_as_it_is() {
    for path in [
        "/x/icon@2x.png",
        "/x/a%41b.pdf",
        "/x/node_modules/@types/a.d.ts",
    ] {
        assert_eq!(text_of(&[Part::File(path.to_owned())]), path);
    }
}

#[test]
fn the_text_of_the_person_stays_as_typed_and_each_part_has_a_line_of_its_own() {
    let before = [
        Part::Text("hello @~/x".to_owned()),
        Part::File("/a @b".to_owned()),
    ];
    assert_eq!(text_of(&before), "hello @~/x\n\nfile:///a %40b");
    let after = [
        Part::File("/a @b".to_owned()),
        Part::Text("hello @~/x".to_owned()),
    ];
    assert_eq!(text_of(&after), "file:///a %40b\nhello @~/x");
}
