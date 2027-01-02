//! The names of files and of contents.

use evomix_host::changes::{ObjectId, RepoPath};

#[test]
fn a_path_never_leads_out_of_the_folder() {
    for path in [
        "a",
        "a/b",
        ".gitignore",
        "..x",
        "a b",
        ".github/x",
        "a/.git.txt",
    ] {
        let found = RepoPath::new(path);
        assert_eq!(
            found.as_ref().map(RepoPath::as_bytes),
            Some(path.as_bytes())
        );
    }
    for path in [
        "", "/", "/a", "a/", "a//b", ".", "..", "../a", "a/..", "a/./b", ".git", "a/.GIT/b", "a\0b",
    ] {
        assert_eq!(RepoPath::new(path), None, "{path:?}");
    }
}

#[test]
fn a_path_shows_bytes_that_are_no_text() {
    let path = RepoPath::new(b"caf\xe9/\xff\xfe.txt".to_vec());
    let shown = path.map(|path| path.to_string());
    assert_eq!(shown.as_deref(), Some(r"caf\xE9/\xFF\xFE.txt"));
}

#[test]
fn a_name_of_a_content_has_its_length() {
    for (text, is_name) in [
        ("4b825dc642cb6eb9a060e54bf8d69288fbee4904", true),
        (
            "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321",
            true,
        ),
        ("4B825DC642CB6EB9A060E54BF8D69288FBEE4904", false),
        ("4b825dc642cb6eb9a060e54bf8d69288fbee490", false),
        ("4b825dc642cb6eb9a060e54bf8d69288fbee490g", false),
        ("", false),
    ] {
        assert_eq!(ObjectId::parse(text).is_some(), is_name, "{text}");
    }
}
