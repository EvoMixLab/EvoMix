use super::*;

/// The three parts of an address and the technical form of its host, as they are written.
fn parts(address: &str) -> (String, String, String, Option<String>) {
    let Address {
        start,
        host,
        end,
        technical,
    } = Address::new(address, false);
    let text = |part: Exact| part.original.unwrap_or_default();
    (text(start), text(host), text(end), technical)
}

#[test]
fn the_host_stands_apart() {
    for (address, start, host, end) in [
        (
            "https://example.com/a?b#c",
            "https://",
            "example.com",
            "/a?b#c",
        ),
        ("http://Example.COM", "http://", "Example.COM", ""),
        (
            "https://example.com:8080/",
            "https://",
            "example.com",
            ":8080/",
        ),
        ("http://[::1]:80/", "http://", "[::1]", ":80/"),
        (
            "https://example.com?a=b@c.org",
            "https://",
            "example.com",
            "?a=b@c.org",
        ),
    ] {
        let expected = (start.to_owned(), host.to_owned(), end.to_owned(), None);
        assert_eq!(parts(address), expected, "{address}");
    }
}

#[test]
fn a_name_in_front_of_the_host_is_no_host() {
    for (address, start, host, end) in [
        (
            "https://good.com@evil.com/x",
            "https://good.com@",
            "evil.com",
            "/x",
        ),
        (
            "https://a@good.com:1@evil.com",
            "https://a@good.com:1@",
            "evil.com",
            "",
        ),
        (
            "https://evil.com\\@good.com/",
            "https://",
            "evil.com",
            "\\@good.com/",
        ),
        (
            "https:/\\evil.com/good.com",
            "https:/\\",
            "evil.com",
            "/good.com",
        ),
    ] {
        let expected = (start.to_owned(), host.to_owned(), end.to_owned(), None);
        assert_eq!(parts(address), expected, "{address}");
    }
}

#[test]
fn a_host_that_people_could_mistake_has_its_technical_form() {
    for (address, host, technical) in [
        // The first letter is Cyrillic.
        ("https://аpple.com/", "аpple.com", "xn--pple-43d.com"),
        ("https://0x7f.1/", "0x7f.1", "127.0.0.1"),
        ("https://ex%61mple.com/", "ex%61mple.com", "example.com"),
        ("https://exa\nmple.com/", "exa\nmple.com", "example.com"),
    ] {
        let (start, shown, end, form) = parts(address);
        assert_eq!(
            (start.as_str(), shown.as_str(), end.as_str()),
            ("https://", host, "/")
        );
        assert_eq!(form.as_deref(), Some(technical));
    }
}

#[test]
fn a_long_address_has_a_gap_behind_its_host() {
    let end = format!("/?{}", "a".repeat(100_000));
    let address = format!("https://example.com{end}");

    let cut = Address::new(&address, false);
    assert_eq!(cut.host.original.as_deref(), Some("example.com"));
    assert!(cut.end.missing > 0.0);
    let whole = Address::new(&address, true);
    assert_eq!(whole.end.original, Some(end));
}

#[test]
fn what_is_no_address_stays_in_one_piece() {
    for address in ["example.com", "", "mailto:a@example.com"] {
        let expected = (address.to_owned(), String::new(), String::new(), None);
        assert_eq!(parts(address), expected);
    }
}
