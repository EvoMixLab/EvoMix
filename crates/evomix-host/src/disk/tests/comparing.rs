//! How a change compares with the file that it would change. A change that cannot be compared keeps
//! the text that the agent gave, and says why.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use evomix_protocol::{EditKind, NotCompared};

use super::{TestResult, edit, temp_folder};
use crate::disk::lead::Session;

#[test]
fn a_file_that_is_not_text_is_not_compared() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.bin"), [0xff, 0xfe, 0x00])?;
    let creating = edit("a.bin", EditKind::Create, "@@ -0,0 +1 @@\n+one\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert!(matches!(edits[0].kind, EditKind::Replace));
    assert!(matches!(edits[0].not_compared, Some(NotCompared::NotText)));
    assert_eq!(edits[0].difference, "+one\n");
    Ok(())
}

#[test]
fn a_file_larger_than_four_mebibytes_is_not_compared() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), vec![b'a'; 4 * 1024 * 1024 + 1])?;
    let creating = edit("a.txt", EditKind::Create, "+one\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert!(matches!(edits[0].kind, EditKind::Replace));
    assert!(matches!(edits[0].not_compared, Some(NotCompared::TooBig)));
    assert_eq!(edits[0].difference, "+one\n");
    Ok(())
}

#[test]
fn a_file_that_cannot_be_read_is_not_readable() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let path = folder.join("a.txt");
    fs::write(&path, "one\n")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000))?;
    // Root reads a file without permissions, so the case cannot happen for it.
    if fs::read(&path).is_ok() {
        return Ok(());
    }
    let creating = edit("a.txt", EditKind::Create, "+one\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert!(matches!(
        edits[0].not_compared,
        Some(NotCompared::NotReadable)
    ));
    assert_eq!(edits[0].difference, "+one\n");
    Ok(())
}

#[test]
fn a_line_end_that_changes_is_a_difference() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "one\r\n")?;
    let creating = edit("a.txt", EditKind::Create, "+one\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert!(matches!(edits[0].kind, EditKind::Change));
    assert_eq!(edits[0].difference, "@@ -1 +1 @@\n-one\r\n+one\n");
    Ok(())
}

#[test]
fn a_missing_final_line_end_in_the_file_is_marked() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "one\ntwo")?;
    let creating = edit("a.txt", EditKind::Create, "+one\n+two\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert_eq!(
        edits[0].difference,
        "@@ -1,2 +1,2 @@\n one\n-two\n\\ No newline at end of file\n+two\n"
    );
    Ok(())
}

#[test]
fn a_new_text_without_a_final_line_end_is_marked_and_has_none_after_its_last_line() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "one\ntwo\n")?;
    let creating = edit(
        "a.txt",
        EditKind::Create,
        "+one\n+two\n\\ No newline at end of file\n",
    );
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert_eq!(
        edits[0].difference,
        "@@ -1,2 +1,2 @@\n one\n-two\n+two\n\\ No newline at end of file\n"
    );
    Ok(())
}

#[test]
fn crlf_and_lf_are_different_line_ends() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "one\r\ntwo\r\n")?;
    let creating = edit("a.txt", EditKind::Create, "+one\n+two\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert_eq!(
        edits[0].difference,
        "@@ -1,2 +1,2 @@\n-one\r\n-two\r\n+one\n+two\n"
    );
    Ok(())
}

#[test]
fn a_change_the_adapter_could_not_compare_is_left_as_given() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "one\n")?;
    for (kind, expected) in [
        (EditKind::Change, EditKind::Change),
        (EditKind::Create, EditKind::Replace),
    ] {
        let mut changing = edit("a.txt", kind, "+y\n");
        changing.not_compared = Some(NotCompared::Unclear);
        let edits = Session::new(&folder)?.files(vec![changing])?;
        assert_eq!(edits[0].kind, expected);
        assert!(matches!(edits[0].not_compared, Some(NotCompared::Unclear)));
        assert_eq!(edits[0].difference, "+y\n");
    }
    Ok(())
}
