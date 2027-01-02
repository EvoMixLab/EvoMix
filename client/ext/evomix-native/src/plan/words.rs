//! Which words of a plan are stressed, and which ones say where a link leads.

use nsh_base::text_view::Inline;

pub const BLANKS: [char; 4] = [' ', '\t', '\n', '\r'];

pub fn plain_text(content: &[Inline]) -> String {
    content.iter().map(Inline::plain_text).collect()
}

/// Whether macOS has a slanted one, which is so for Latin, Greek and Cyrillic.
pub fn is_slanted(letter: char) -> bool {
    letter.is_alphanumeric() && letter < '\u{530}'
}

/// Whether stressed words can stand beside this letter, or at an end of the plan.
pub fn is_apart(letter: Option<char>, signs: &str, stars: &str) -> bool {
    letter.is_none_or(|letter| {
        // Chinese and Japanese have no blanks between words, and a single star is rare there.
        let is_other = !letter.is_ascii() && (stars.len() > 1 || !letter.is_alphanumeric());
        BLANKS.contains(&letter) || is_other || signs.contains(letter)
    })
}

/// Whether stressed words can begin or end with this letter.
pub fn is_edge(letter: Option<char>, signs: &str, stars: &str) -> bool {
    letter.is_some_and(|letter| {
        // In paths, two stars always stand beside a "/".
        let is_word = stars.len() > 1 && letter != '/';
        is_word || letter.is_alphanumeric() || !letter.is_ascii() || signs.contains(letter)
    })
}

/// Whether people see that there is a link, and its words name no other place than its address, as
/// "example.com" and "login.ts" can.
pub fn is_clear_link(words: &str, address: &str) -> bool {
    if !words.contains(char::is_alphanumeric) {
        return false;
    }
    if words.contains("://") {
        return words == address;
    }
    if words.contains(BLANKS) || !words.contains('.') {
        return true;
    }
    let (words, address) = (words.to_lowercase(), address.to_lowercase());
    let Some((_, place)) = address.split_once("://") else {
        return address.contains(&words);
    };
    // Every host can have "example.com" in its path, or in the middle of its name.
    let rest = place
        .trim_start_matches("www.")
        .strip_prefix(words.trim_start_matches("www."));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}
