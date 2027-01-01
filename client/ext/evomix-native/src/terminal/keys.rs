//! The keys that go to the program.

use evomix_protocol::terminal::Input;
use nsh_core::element::{KeyOptions, on_key_with};
use nsh_core::keymap::When;
use nsh_core::prelude::*;

use super::Parts;

/// What nsh has got from the keyboard, or from the clipboard, which it puts between two marks.
pub(super) fn input(data: &str) -> Input {
    let pasted = data.strip_prefix("\x1b[200~");
    match pasted.and_then(|rest| rest.strip_suffix("\x1b[201~")) {
        Some(text) => Input::Paste(text.to_owned()),
        None => Input::Keys(data.to_owned()),
    }
}

/// Sends the keys that the terminal of nsh does not know, as long as the keyboard is in `area`.
pub(super) fn bind(area: ElementRef, parts: Parts) {
    let has_keyboard = signal(false);
    area.on_focus_in(move || has_keyboard.set(true));
    area.on_focus_out(move || has_keyboard.set(false));
    effect(move || {
        if !has_keyboard.get() {
            return;
        }
        let keys = [
            ("shift+enter", Input::LineBreak),
            ("alt+enter", Input::LineBreak),
            // The underscore is the minus with Shift.
            ("ctrl+shift+-", Input::Keys("\x1f".to_owned())),
        ];
        for (keys, input) in keys {
            let parts = parts.clone();
            let options = KeyOptions {
                when: When::Always,
                repeat: true,
                for_focus: true,
                ..KeyOptions::default()
            };
            on_key_with(keys, options, move |_| parts.send(input.clone()));
        }
    });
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
