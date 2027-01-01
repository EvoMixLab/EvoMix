//! The addresses of the links that a program shows.

use url::{Position, Url};

/// How many letters of an address are shown.
const SHOWN: usize = 200;
/// How many letters stay before and behind a gap, at the least.
const AROUND_GAP: usize = 30;

/// An address that a click may open. Any program on the computer can claim a scheme, so the text
/// of a program opens web pages and mail only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Address(Url);

impl Address {
    pub fn of(link: &str) -> Option<Self> {
        let address = Url::parse(link).ok()?;
        matches!(address.scheme(), "https" | "http" | "mailto").then_some(Self(address))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The address for a person. A very long one has a gap, but never in the part that says where
    /// it leads.
    pub fn shown(&self) -> String {
        let end_of_place = match self.0.scheme() {
            "mailto" => Position::AfterPath,
            _ => Position::BeforePath,
        };
        let place = &self.0[..end_of_place];
        let rest: Vec<char> = self.0[end_of_place..].chars().collect();
        let around = (SHOWN.saturating_sub(place.len() + 1) / 2).max(AROUND_GAP);
        if rest.len() <= 2 * around + 1 {
            return self.as_str().to_owned();
        }
        let begin: String = rest[..around].iter().collect();
        let end: String = rest[rest.len() - around..].iter().collect();
        format!("{place}{begin}\u{2026}{end}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(link: &str) -> Option<String> {
        Address::of(link).map(|address| address.shown())
    }

    #[test]
    fn only_web_pages_and_mail_open() {
        for link in [
            "https://a.example/b?c=d#e",
            "http://a.example/",
            "mailto:someone@a.example?subject=x",
        ] {
            assert_eq!(shown(link).as_deref(), Some(link));
        }
        for link in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "vscode://file/a",
            "https://",
            "/etc/passwd",
            "",
        ] {
            assert_eq!(shown(link), None, "{link}");
        }
    }

    #[test]
    fn letters_that_look_like_others_show_what_they_are() {
        // The first letter is Cyrillic.
        let link = "https://\u{430}.example/\u{202e}x";
        let expected = "https://xn--80a.example/%E2%80%AEx";
        assert_eq!(shown(link).as_deref(), Some(expected));
    }

    #[test]
    fn a_long_address_has_a_gap_behind_the_place_that_it_leads_to() {
        for (host, expected) in [("a.example", 200), ("ab.example", 199)] {
            let link = format!("https://{host}/{}end", "x".repeat(2000));
            let text = shown(&link).unwrap_or_default();
            assert_eq!(text.chars().count(), expected, "{text}");
            assert!(text.starts_with(&format!("https://{host}/xxx")) && text.ends_with("xxxend"));
            assert!(text.contains("x\u{2026}x"));
        }
        let fits = format!("https://a.example/{}", "x".repeat(182));
        assert_eq!(shown(&fits).as_deref(), Some(fits.as_str()));

        let host = format!("{}.example", vec!["a".repeat(50); 4].join("."));
        let text = shown(&format!("https://{host}/{}", "x".repeat(2000))).unwrap_or_default();
        assert!(text.starts_with(&format!("https://{host}/x")), "{text}");

        let person = format!("{}@b.example", "a".repeat(300));
        let text = shown(&format!("mailto:{person}?body={}", "x".repeat(500)));
        let text = text.unwrap_or_default();
        assert!(
            text.starts_with(&format!("mailto:{person}?body=x")),
            "{text}"
        );
        assert!(text.contains('\u{2026}'));
    }
}
