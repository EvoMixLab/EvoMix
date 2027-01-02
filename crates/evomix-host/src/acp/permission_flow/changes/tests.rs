use std::fs;
use std::process::Command;

use serde_json::json;

use super::NoDiff::{NotFound, NotReadable, NotText, TooBig, Unclear};
use super::*;

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// What Claude Code 2.1.335 and 2.1.358 have written.
#[test]
fn a_new_text_is_written_as_claude_code_does_it() {
    for (file, text, after) in [
        ("", "a\n", "a\n"),
        ("\u{feff}a\n", "c\n", "\u{feff}c\n"),
        ("\u{feff}a\n", "\u{feff}c\n", "\u{feff}c\n"),
        ("a\n", "\u{feff}c\n", "\u{feff}c\n"),
        // It does not keep the line ends.
        ("a\r\nb\r\n", "c\nd\n", "c\nd\n"),
        ("a\n", "c\r\nd\re\n", "c\r\nd\re\n"),
    ] {
        assert_eq!(written(file, text.to_owned()), after, "{file:?}");
    }
}

/// What Claude Code 2.1.335 and 2.1.358 have written.
#[test]
fn an_edit_does_what_claude_code_does() {
    for (file, old, new, is_everywhere, after) in [
        ("a\nb\n", "a", "c", false, "c\nb\n"),
        ("a\nb\nc\n", "b", "\n", false, "a\n\n\nc\n"),
        ("\u{feff}a\nb\n", "a", "c", false, "\u{feff}c\nb\n"),
        ("a b\nb\n", "b", "$& $$", true, "a $& $$\n$& $$\n"),
        ("aaaaa\n", "aa", "b", true, "bba\n"),
        ("ab", "b", "c\nd", false, "ac\nd"),
        ("a\rb\nc\n", "c", "d\ne", false, "a\rb\nd\ne\n"),
        // From nothing, in a file without anything but blanks.
        ("", "", "x\n", false, "x\n"),
        (" \n", "", "x\n", false, "x\n"),
        ("\u{feff} \n", "", "x\n", false, "\u{feff}x\n"),
        (" \r\n \r\n", "", "x\ny", false, "x\r\ny"),
        // The line break goes too.
        (
            "umask 077 # strict\nchmod 600 key\n",
            " strict",
            "",
            false,
            "umask 077 #chmod 600 key\n",
        ),
        ("a\nb\nc\nd\n", "b\nc", "", false, "a\nd\n"),
        ("a\n", "a", "", false, ""),
        // There is none to take.
        ("a x b\nc\n", " x", "", false, "a b\nc\n"),
        ("a\nb", "b", "", false, "a\n"),
        ("a\nb\n\nc\n", "b\n", "", false, "a\n\nc\n"),
        // If there is one anywhere, only these places go.
        ("a x b\nx\nx c\n", "x", "", true, "a x b\nx c\n"),
        ("x\ny\nx\nz\nx", "x", "", true, "y\nz\nx"),
        ("x\ny x\nx", "x", "", true, "y x"),
        // Windows line ends.
        ("a\r\nb\r\nc\r\n", "a\nb", "d\ne", false, "d\r\ne\r\nc\r\n"),
        (
            "a\r\nb\r\nc\r\n",
            "b",
            "d\ne",
            false,
            "a\r\nd\r\ne\r\nc\r\n",
        ),
        ("a\r\nb\r\nc\r\n", "b", "", false, "a\r\nc\r\n"),
        (
            "\u{feff}a\r\nb\r\n",
            "a",
            "c\nd",
            false,
            "\u{feff}c\r\nd\r\nb\r\n",
        ),
    ] {
        let result = edited(file, old, new, is_everywhere);
        assert_eq!(result.as_deref(), Ok(after), "{file:?}: {old:?} to {new:?}");
    }
}

#[test]
fn what_is_not_certain_has_no_difference() {
    for (file, old, new, reason) in [
        // Claude Code finds it, and writes curly ones.
        (
            "say \u{201c}hi\u{201d}\n",
            "say \"hi\"",
            "say \"ho\"",
            NotFound,
        ),
        // 2.1.335 gives all lines the same end then, and 2.1.358 leaves the others alone.
        ("a\r\nb\nc\n", "b", "d\ne", Unclear),
        ("a\rb\r\n", "b", "c", Unclear),
        ("a\n", "a", "b\r\nc", Unclear),
        // Claude Code would not ask for these.
        ("a\na\n", "a", "b", Unclear),
        ("a\n", "", "x\n", Unclear),
    ] {
        assert_eq!(
            edited(file, old, new, false),
            Err(reason),
            "{file:?}: {old:?}"
        );
    }
    // Claude Code only sees the line ends that come early enough.
    for (length, is_clear) in [(SAMPLE - 2, true), (SAMPLE - 1, false)] {
        let file = format!("{}\r\nb\r\n", "a".repeat(length));
        assert_eq!(edited(&file, "b", "c", false).is_ok(), is_clear, "{length}");
    }
}

/// Otherwise a model could fill the memory with two short texts.
#[test]
fn a_change_cannot_grow_without_a_limit() -> TestResult {
    let (file, new) = ("a".repeat(LARGEST), "b".repeat(LARGEST));
    assert_eq!(edited(&file, "a", &new, true), Err(TooBig));

    let folder = tempfile::tempdir()?;
    for (length, expected) in [(LARGEST, None), (LARGEST + 1, Some(TooBig))] {
        let write = Input::Write {
            file_path: folder.path().join("new").display().to_string(),
            content: "a".repeat(length),
        };
        assert_eq!(write.difference().err(), expected, "{length}");
    }
    Ok(())
}

#[test]
fn only_a_text_that_can_be_read_is_compared() -> TestResult {
    let folder = tempfile::tempdir()?;
    let place = |name: &str| folder.path().join(name);
    fs::write(place("text"), "a\n")?;
    fs::write(place("zero"), "a\0")?;
    fs::write(place("latin"), b"caf\xe9")?;
    fs::write(place("most"), "a".repeat(LARGEST))?;
    fs::write(place("big"), "a".repeat(LARGEST + 1))?;
    let pipe = Command::new("mkfifo").arg(place("pipe")).status()?;
    assert!(pipe.success());
    assert_eq!(read(&place("text")), Ok(Some("a\n".to_owned())));
    assert_eq!(read(&place("none")), Ok(None));
    assert_eq!(read(&place("none/none")), Ok(None));
    assert!(read(&place("most")).is_ok_and(|text| text.is_some()));
    for (name, reason) in [
        ("zero", NotText),
        ("latin", NotText),
        ("big", TooBig),
        ("", NotReadable),
        ("pipe", NotReadable),
        ("../text", Unclear),
    ] {
        assert_eq!(read(&place(name)), Err(reason), "{name}");
    }
    assert_eq!(read(Path::new("/net/example.invalid/a")), Err(NotReadable));
    assert_eq!(read(Path::new("text")), Err(Unclear));
    assert_eq!(json!(NotReadable), json!("not_readable"));
    Ok(())
}
