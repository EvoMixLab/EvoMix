//! The keys that go to the program.

use evomix_protocol::terminal::Input;

/// What nsh has got from the keyboard, or from the clipboard, which it puts between two marks.
pub(super) fn input(data: &str) -> Input {
    let pasted = data.strip_prefix("\x1b[200~");
    match pasted.and_then(|rest| rest.strip_suffix("\x1b[201~")) {
        Some(text) => Input::Paste(text.to_owned()),
        None => Input::Keys(data.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_between_the_marks_is_pasted() {
        assert_eq!(
            input("\x1b[200~a\rb\x1b[201~"),
            Input::Paste("a\rb".to_owned())
        );
        assert_eq!(input("\x1b[200~\x1b[201~"), Input::Paste(String::new()));
        for keys in ["a", "\x1b", "\x1b[A", "\x1b[200~"] {
            assert_eq!(input(keys), Input::Keys(keys.to_owned()));
        }
    }
}
