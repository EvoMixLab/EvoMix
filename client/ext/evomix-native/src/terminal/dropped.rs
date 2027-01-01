//! Files that somebody drops on a terminal.

use url::Url;

/// The signs that mean nothing special in a shell.
const PLAIN: &str = "/._-+,:@%";

/// The paths of these files as somebody would type them, with a space between. `None` if there is
/// no file, because a program takes an empty paste for a picture on the clipboard.
pub(super) fn paths(uris: &[String]) -> Option<String> {
    let paths = uris
        .iter()
        .filter_map(|uri| Url::parse(uri).ok()?.to_file_path().ok());
    let typed: Vec<String> = paths.map(|path| typed(&path.to_string_lossy())).collect();
    (!typed.is_empty()).then(|| typed.join(" "))
}

/// With a backslash before each special sign. Only ASCII has special ones.
fn typed(path: &str) -> String {
    let mut text = String::with_capacity(path.len());
    for letter in path.chars() {
        if letter.is_ascii() && !letter.is_ascii_alphanumeric() && !PLAIN.contains(letter) {
            text.push('\\');
        }
        text.push(letter);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_are_typed_as_paths() {
        let cases = [
            (vec!["file:///tmp/a%20b.txt"], r"/tmp/a\ b.txt"),
            (vec!["file:///tmp/plain-1_2.3"], "/tmp/plain-1_2.3"),
            (
                vec!["file:///tmp/it's%20(1)%20$HOME%5C%22%60*.png"],
                r#"/tmp/it\'s\ \(1\)\ \$HOME\\\"\`\*.png"#,
            ),
            // An accent that is a letter of its own, and the space in the names of screenshots.
            (
                vec!["file:///e%CC%81/4.05%E2%80%AFPM.png"],
                "/e\u{301}/4.05\u{202f}PM.png",
            ),
            (vec!["file:///a%20b", "file:///c/"], r"/a\ b /c/"),
        ];
        for (uris, expected) in cases {
            let uris: Vec<String> = uris.into_iter().map(str::to_owned).collect();
            assert_eq!(paths(&uris).as_deref(), Some(expected), "{uris:?}");
        }
        let none = ["https://a.example/b", "nothing"].map(str::to_owned);
        assert_eq!(paths(&none), None);
    }
}
