use super::{Host, RenameError};
use crate::SessionId;

/// In characters, as Rust counts them.
const LONGEST_TITLE: usize = 200;

impl Host {
    /// Gives a session a title, which counts more than the automatic one. Every run of white space in it
    /// becomes one blank. An empty title brings the automatic one back.
    pub async fn rename(&self, session: &SessionId, title: &str) -> Result<(), RenameError> {
        let title = one_line(title)?;
        let renamed = self.store.rename(session, title).await;
        renamed.map_err(RenameError::Store)
    }
}

/// The title as it is kept, if anything is left of it.
fn one_line(title: &str) -> Result<Option<String>, RenameError> {
    let words: Vec<_> = title.split_whitespace().collect();
    let title = words.join(" ");
    if title.chars().count() > LONGEST_TITLE {
        let allowed = LONGEST_TITLE;
        return Err(RenameError::TooLong { allowed });
    }
    Ok(Some(title).filter(|title| !title.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_one_line_without_blanks_around_it() {
        for (given, kept) in [
            ("Fix the login", Some("Fix the login")),
            ("  Fix \t the\r\n\nlogin\u{a0}", Some("Fix the login")),
            ("Fix\u{2028}the\u{3000}login\u{85}", Some("Fix the login")),
            ("", None),
            (" \u{3000}\n\t", None),
        ] {
            let title = one_line(given);
            assert!(
                matches!(&title, Ok(title) if title.as_deref() == kept),
                "{given:?}: {title:?}"
            );
        }
    }

    #[test]
    fn only_what_is_left_counts_towards_the_length() {
        let (one, other, blanks) = ("é".repeat(100), "👍".repeat(99), " ".repeat(300));
        let longest = one_line(&format!("{blanks}{one}{blanks}{other}{blanks}"));
        assert_eq!(longest.ok().flatten(), Some(format!("{one} {other}")));

        let too_long = one_line(&format!("{one} {other}é"));
        assert!(
            matches!(too_long, Err(RenameError::TooLong { allowed: 200 })),
            "{too_long:?}"
        );
    }
}
