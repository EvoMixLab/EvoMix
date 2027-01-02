//! What the disk says about paths, moves and changes. Links are made in temporary folders, and the
//! folders are named by their real places, because the system may have links above them.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use evomix_protocol::{
    About, Action, Approval, EditKind, FileEdit, NotCompared, Refusals, Request,
};
use tokio::task::JoinError;

use super::diff::unified;
use super::lead::Session;
use super::{Checked, Disk, TIMED_OUT, within};
use crate::{Event, Step};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn temp_folder() -> Result<(tempfile::TempDir, PathBuf), std::io::Error> {
    let dir = tempfile::tempdir()?;
    let real = fs::canonicalize(dir.path())?;
    Ok((dir, real))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn edit(path: &str, kind: EditKind, difference: &str) -> FileEdit {
    FileEdit {
        path: path.to_owned(),
        leads_to: None,
        is_outside: false,
        kind,
        difference: difference.to_owned(),
        not_compared: None,
    }
}

fn asking(id: &str, action: Action) -> Event {
    let request = Request {
        subagent: None,
        call: None,
        reason: None,
        refusals: Refusals {
            ends_turn: true,
            goes_on: true,
            with_reason: true,
        },
        about: About::Approval(Approval {
            action,
            details: Vec::new(),
            grants: Vec::new(),
            only_subagent: false,
        }),
    };
    Event::Asked {
        id: id.to_owned(),
        request: Box::new(request),
    }
}

fn step_with(events: Vec<Event>) -> Step {
    Step {
        lines: Vec::new(),
        events,
        start_again: false,
    }
}

#[test]
fn a_plain_path_in_the_folder_leads_nowhere_and_stays_inside() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "x")?;
    let location = Session::new(&folder)?.locate("a.txt")?;
    assert_eq!(location.leads_to, None);
    assert!(!location.is_outside);
    Ok(())
}

#[test]
fn a_link_inside_the_folder_leads_to_its_target() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("target.txt"), "x")?;
    symlink(folder.join("target.txt"), folder.join("link.txt"))?;
    let location = Session::new(&folder)?.locate("link.txt")?;
    assert_eq!(location.leads_to, Some(text(&folder.join("target.txt"))));
    assert!(!location.is_outside);
    Ok(())
}

#[test]
fn a_link_out_of_the_folder_leads_outside() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let (_other_dir, other) = temp_folder()?;
    fs::write(other.join("secret.txt"), "x")?;
    symlink(other.join("secret.txt"), folder.join("link.txt"))?;
    let location = Session::new(&folder)?.locate("link.txt")?;
    assert_eq!(location.leads_to, Some(text(&other.join("secret.txt"))));
    assert!(location.is_outside);
    Ok(())
}

#[test]
fn a_dangling_link_leads_to_where_the_new_file_would_go() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let (_other_dir, other) = temp_folder()?;
    symlink(other.join("new.txt"), folder.join("link.txt"))?;
    let location = Session::new(&folder)?.locate("link.txt")?;
    assert_eq!(location.leads_to, Some(text(&other.join("new.txt"))));
    assert!(location.is_outside);
    Ok(())
}

#[test]
fn a_path_that_does_not_exist_yet_stays_where_it_is() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let location = Session::new(&folder)?.locate("sub/new.txt")?;
    assert_eq!(location.real, folder.join("sub/new.txt"));
    assert_eq!(location.leads_to, None);
    assert!(!location.is_outside);
    Ok(())
}

#[test]
fn a_move_covers_both_places() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let (_other_dir, other) = temp_folder()?;
    fs::write(folder.join("a.txt"), "x")?;
    symlink(&other, folder.join("out"))?;
    let moving = edit(
        "a.txt",
        EditKind::Move {
            to: "out/b.txt".to_owned(),
            leads_to: None,
        },
        "",
    );
    let edits = Session::new(&folder)?.files(vec![moving])?;
    assert_eq!(edits.len(), 1);
    assert!(edits[0].is_outside);
    assert_eq!(edits[0].leads_to, None);
    let EditKind::Move { to, leads_to } = &edits[0].kind else {
        return Err("the change is not a move".into());
    };
    assert_eq!(to, "out/b.txt");
    assert_eq!(leads_to, &Some(text(&other.join("b.txt"))));
    Ok(())
}

#[test]
fn a_move_onto_a_file_that_is_there_adds_the_deletion_of_that_file() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "x")?;
    fs::write(folder.join("b.txt"), "old\n")?;
    let moving = edit(
        "a.txt",
        EditKind::Move {
            to: "b.txt".to_owned(),
            leads_to: None,
        },
        "",
    );
    let edits = Session::new(&folder)?.files(vec![moving])?;
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[1].path, "b.txt");
    assert!(matches!(edits[1].kind, EditKind::Delete));
    assert_eq!(edits[1].difference, "@@ -1 +0,0 @@\n-old\n");
    assert!(edits[1].not_compared.is_none());
    Ok(())
}

#[test]
fn a_new_file_over_a_file_that_is_there_is_a_change_with_the_difference() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "one\ntwo\n")?;
    let creating = edit("a.txt", EditKind::Create, "+one\n+three\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert_eq!(edits.len(), 1);
    assert!(matches!(edits[0].kind, EditKind::Change));
    assert_eq!(edits[0].difference, "@@ -1,2 +1,2 @@\n one\n-two\n+three\n");
    assert!(edits[0].not_compared.is_none());
    Ok(())
}

#[test]
fn a_new_file_where_nothing_is_stays_a_new_file() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let creating = edit("a.txt", EditKind::Create, "+one\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert!(matches!(edits[0].kind, EditKind::Create));
    assert_eq!(edits[0].difference, "+one\n");
    Ok(())
}

#[test]
fn a_file_that_is_not_text_is_not_compared() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.bin"), [0xff, 0xfe, 0x00])?;
    let creating = edit("a.bin", EditKind::Create, "+one\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert!(matches!(edits[0].kind, EditKind::Change));
    assert!(matches!(edits[0].not_compared, Some(NotCompared::NotText)));
    assert_eq!(edits[0].difference, "");
    Ok(())
}

#[test]
fn a_file_larger_than_four_mebibytes_is_not_compared() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), vec![b'a'; 4 * 1024 * 1024 + 1])?;
    let creating = edit("a.txt", EditKind::Create, "+one\n");
    let edits = Session::new(&folder)?.files(vec![creating])?;
    assert!(matches!(edits[0].not_compared, Some(NotCompared::TooBig)));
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
    Ok(())
}

#[test]
fn the_smallest_difference_is_taken_within_the_budget() {
    assert_eq!(
        unified("a\nb\nc\n", "a\nc\nb\n", Duration::from_secs(1)),
        "@@ -1,3 +1,3 @@\n a\n-b\n c\n+b\n"
    );
}

#[test]
fn a_spent_budget_shows_the_changed_middle_whole() {
    assert_eq!(
        unified("a\nb\nc\n", "a\nc\nb\n", Duration::ZERO),
        "@@ -1,3 +1,3 @@\n a\n-b\n-c\n+c\n+b\n"
    );
}

#[test]
fn no_change_is_no_difference() {
    assert_eq!(unified("a\nb\n", "a\nb\n", Duration::from_secs(1)), "");
}

#[tokio::test]
async fn a_step_without_requests_to_change_files_is_not_looked_at() {
    let checked = Disk::new(PathBuf::from("/nonexistent"))
        .check(&step_with(Vec::new()))
        .await;
    assert!(checked.is_empty());
}

#[tokio::test]
async fn a_request_to_change_files_comes_back_with_the_difference_on_the_disk() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    fs::write(folder.join("a.txt"), "one\ntwo\n")?;
    let creating = edit("a.txt", EditKind::Create, "+one\n+three\n");
    let step = step_with(vec![asking("go", Action::Files(vec![creating]))]);
    let checked = Disk::new(folder).check(&step).await;
    let Some(Ok(Action::Files(edits))) = checked.get("go") else {
        return Err("the request got no answer from the disk".into());
    };
    assert!(matches!(edits[0].kind, EditKind::Change));
    assert_eq!(edits[0].difference, "@@ -1,2 +1,2 @@\n one\n-two\n+three\n");
    Ok(())
}

#[tokio::test]
async fn a_disk_that_does_not_answer_in_time_gives_each_request_the_reason() {
    let never = std::future::pending::<Result<Checked, JoinError>>();
    let answers = within(
        Duration::from_millis(10),
        vec!["1".to_owned(), "2".to_owned()],
        never,
    )
    .await;
    for id in ["1", "2"] {
        assert_eq!(
            answers[id].as_ref().err().map(String::as_str),
            Some(TIMED_OUT)
        );
    }
}
