//! What the person sees of a change to a file.

use evomix_protocol::{Action, Detail, EditKind, FileEdit};
use serde_json::{Value, json};

use super::{detail, permission, shown_approval};
use crate::TestResult;

/// The one file that this tool changes, and the details.
fn change(tool: &str, input: Value) -> TestResult<(FileEdit, Vec<Detail>)> {
    let approval = shown_approval(permission(tool, input))?;
    match approval.action {
        Action::Files(mut files) if files.len() == 1 => Ok((files.remove(0), approval.details)),
        other => Err(format!("one file, not {other:?}").into()),
    }
}

fn file(kind: EditKind, difference: &str) -> FileEdit {
    FileEdit {
        path: "/work/a.txt".to_owned(),
        leads_to: None,
        is_outside: false,
        kind,
        difference: difference.to_owned(),
        not_compared: None,
    }
}

/// The host looks whether the file is there already.
#[test]
fn a_written_file_is_new_and_has_its_whole_text() -> TestResult {
    let cases = [
        ("one\ntwo\n", "@@ -0,0 +1,2 @@\n+one\n+two\n"),
        ("one", "@@ -0,0 +1 @@\n+one\n\\ No newline at end of file\n"),
        ("", ""),
    ];
    for (text, difference) in cases {
        let input = json!({"file_path": "/work/a.txt", "content": text});
        let expected = (file(EditKind::Create, difference), Vec::new());
        assert_eq!(change("Write", input)?, expected);
    }
    let input = json!({"file_path": "/work/a..b/..c", "content": ""});
    assert_eq!(change("Write", input)?.0.path, "/work/a..b/..c");
    Ok(())
}

fn edit(old: &str, new: &str) -> TestResult<String> {
    let input = json!({"file_path": "/work/a.txt", "old_string": old, "new_string": new});
    let (file, details) = change("Edit", input)?;
    assert_eq!(file.kind, EditKind::Change);
    assert!(details.is_empty(), "{details:?}");
    Ok(file.difference)
}

/// Nobody has looked into the file, so no line says where in it the text stands.
#[test]
fn an_edit_has_the_old_text_and_the_new_one() -> TestResult {
    let cases = [
        ("old", "new", "-old\n+new\n"),
        ("a\nb\nc\n", "a\nB\nc\n", " a\n-b\n+B\n c\n"),
        ("a\nb", "a\nb\nc", " a\n-b\n+b\n+c\n"),
        ("a\na\n", "a\n", " a\n-a\n"),
    ];
    for (old, new, difference) in cases {
        assert_eq!(edit(old, new)?, difference, "{old:?} {new:?}");
    }
    Ok(())
}

/// Of what stays, only the three lines next to the change are there.
#[test]
fn an_edit_has_three_lines_around_the_change() -> TestResult {
    let old = "1\n2\n3\n4\nx\n5\n6\n7\n8\n";
    let difference = " 2\n 3\n 4\n-x\n+y\n 5\n 6\n 7\n";
    assert_eq!(edit(old, &old.replace('x', "y"))?, difference);
    Ok(())
}

/// Otherwise nobody could see that the next line of the file moves up or down. Claude Code also takes the
/// line break behind a text away if nothing comes in its place.
#[test]
fn a_line_break_that_goes_or_comes_at_the_end_has_a_remark() -> TestResult {
    let cases = [
        ("a\n", "a", "-a\n\\ ␊\n+a\n"),
        ("x\na", "x\na\n", " x\n-a\n+a\n\\ ␊\n"),
        ("a\n", "a\nb", "-a\n\\ ␊\n+a\n+b\n"),
        ("a\nb", "a\n", "-a\n-b\n+a\n\\ ␊\n"),
        (" # strict\n", "", "- # strict\n\\ ␊\n"),
        (" # strict", "", "- # strict\n\\ ␊\n"),
    ];
    for (old, new, difference) in cases {
        assert_eq!(edit(old, new)?, difference, "{old:?} {new:?}");
    }
    assert_eq!(
        edit("a\r\n", "a\n")?,
        "-a\r\n+a\n",
        "the panel marks the return"
    );
    Ok(())
}

#[test]
fn an_edit_of_nothing_is_a_new_file() -> TestResult {
    let input = json!({"file_path": "/work/a.txt", "old_string": "", "new_string": "one\n"});
    let expected = (file(EditKind::Create, "@@ -0,0 +1 @@\n+one\n"), Vec::new());
    assert_eq!(change("Edit", input)?, expected);
    Ok(())
}

#[test]
fn an_edit_in_every_place_says_so() -> TestResult {
    for (flag, details) in [
        (true, vec![detail("replace_all", "true")]),
        (false, Vec::new()),
    ] {
        let input = json!({"file_path": "/work/a.txt", "old_string": "a", "new_string": "b",
            "replace_all": flag});
        let expected = (file(EditKind::Change, "-a\n+b\n"), details);
        assert_eq!(change("Edit", input)?, expected);
    }
    Ok(())
}
