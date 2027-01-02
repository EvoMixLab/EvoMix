//! What the person sees of a change to a file.

use evomix_protocol::{Action, Detail, EditKind, FileEdit, NotCompared};
use serde_json::{Value, json};

use super::{detail, permission, shown_approval};
use crate::TestResult;

/// The one file that this tool changes, and the details.
fn change(tool: &str, input: Value) -> TestResult<(FileEdit, Vec<Detail>)> {
    change_of(permission(tool, input))
}

fn change_of(request: Value) -> TestResult<(FileEdit, Vec<Detail>)> {
    let approval = shown_approval(request)?;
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
    ];
    for (text, difference) in cases {
        let input = json!({"file_path": "/work/a.txt", "content": text});
        let expected = (file(EditKind::Create, difference), Vec::new());
        assert_eq!(change("Write", input)?, expected);
    }
    let input = json!({"file_path": "/work/a..b/..c", "content": "a"});
    assert_eq!(change("Write", input)?.0.path, "/work/a..b/..c");
    Ok(())
}

/// No line of a difference says that nothing is left of a file or a cell.
#[test]
fn an_empty_new_text_is_a_detail() -> TestResult {
    let input = json!({"file_path": "/work/a.txt", "content": ""});
    let expected = (file(EditKind::Create, ""), vec![detail("content", "")]);
    assert_eq!(change("Write", input)?, expected);

    let input = json!({"notebook_path": "/work/a.txt", "cell_id": "c1", "new_source": ""});
    let (file, details) = change("NotebookEdit", input)?;
    assert_eq!(file.difference, "");
    let replaced = detail("edit_mode", "replace");
    let expected = [detail("cell_id", "c1"), detail("new_source", ""), replaced];
    assert_eq!(details, expected);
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

/// The host compares the new file with the one that is there. What Claude Code does with the texts of an edit
/// is already in it.
#[test]
fn a_change_has_the_whole_new_file_if_the_server_knows_it() -> TestResult {
    for (tool, input) in [
        (
            "Write",
            json!({"file_path": "/work/a.txt", "content": "a\n"}),
        ),
        (
            "Edit",
            json!({"file_path": "/work/a.txt", "old_string": " b", "new_string": ""}),
        ),
    ] {
        let request = becoming(permission(tool, input), "a b\n", "\u{feff}a\n");
        let difference = "@@ -0,0 +1 @@\n+\u{feff}a\n";
        let expected = (file(EditKind::Create, difference), Vec::new());
        assert_eq!(change_of(request)?, expected, "{tool}");
    }
    Ok(())
}

/// The same request, and the server knows the file before and after the change.
fn becoming(mut request: Value, before: &str, after: &str) -> Value {
    let diff = json!({"type": "diff", "path": "/work/a.txt", "oldText": before, "newText": after});
    request["params"]["toolCall"]["content"] = json!([diff]);
    request
}

/// The difference of the whole file shows the change, but not where to look for it.
#[test]
fn an_edit_that_is_hard_to_find_keeps_its_two_texts() -> TestResult {
    let texts = [detail("old_string", "b"), detail("new_string", "")];
    let everywhere = [&texts[..], &[detail("replace_all", "true")]].concat();
    for (is_everywhere, before, after, details) in [
        (false, 2_000, 2_000, Vec::new()),
        (false, 2_000, 2_001, texts.to_vec()),
        (false, 2_001, 2_000, texts.to_vec()),
        (true, 1, 1, everywhere),
    ] {
        let input = json!({"file_path": "/work/a.txt", "old_string": "b", "new_string": "",
            "replace_all": is_everywhere});
        let [before, after] = [before, after].map(|length| "a".repeat(length));
        let (file, seen) = change_of(becoming(permission("Edit", input), &before, &after))?;
        assert_eq!(file.kind, EditKind::Create);
        let lengths = (before.len(), after.len());
        assert_eq!(seen, details, "{is_everywhere} {lengths:?}");
    }
    Ok(())
}

#[test]
fn a_change_that_the_server_cannot_work_out_has_its_texts_and_the_reason() -> TestResult {
    for (reason, not_compared) in [
        ("too_big", NotCompared::TooBig),
        ("not_text", NotCompared::NotText),
        ("not_found", NotCompared::NotFound),
        ("not_readable", NotCompared::NotReadable),
        ("unclear", NotCompared::Unclear),
    ] {
        let input = json!({"file_path": "/work/a.txt", "old_string": "a", "new_string": "b"});
        let mut request = permission("Edit", input);
        request["params"]["_meta"]["evomix/noDiff"] = json!(reason);
        let expected = FileEdit {
            not_compared: Some(not_compared),
            ..file(EditKind::Change, "-a\n+b\n")
        };
        assert_eq!(change_of(request)?, (expected, Vec::new()), "{reason}");
    }
    Ok(())
}

/// Nobody works out its whole file. Of a cell that goes, Claude also sends a text, which means nothing. Without
/// a mode, the new text takes the place of what the cell has now.
#[test]
fn a_notebook_has_the_new_text_of_its_cell() -> TestResult {
    let [cell, text] = [detail("cell_id", "c1"), detail("new_source", "one\ntwo")];
    for (mode, shown, difference, others) in [
        (Some("insert"), "insert", "+one\n+two\n", vec![cell.clone()]),
        (Some("delete"), "delete", "", vec![cell.clone(), text]),
        (None, "replace", "+one\n+two\n", vec![cell]),
    ] {
        let input = json!({"notebook_path": "/work/a.txt", "cell_id": "c1", "new_source": "one\ntwo",
            "edit_mode": mode});
        let expected = FileEdit {
            not_compared: Some(NotCompared::Unclear),
            ..file(EditKind::Change, difference)
        };
        let details = [others, vec![detail("edit_mode", shown)]].concat();
        assert_eq!(change("NotebookEdit", input)?, (expected, details));
    }
    Ok(())
}
