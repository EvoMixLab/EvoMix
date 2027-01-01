use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use evomix_protocol::{Attachment, AttachmentCopy, AttachmentKind};
use tempfile::TempDir;
use tokio::sync::mpsc as queue;
use tokio::time::{Instant, sleep, timeout};

use super::{Leftovers, Removal, settle};
use crate::attachments::Attachments;
use crate::attachments::disks::Disks;
use crate::attachments::tests::WAIT;
use crate::{Store, StoreError};

type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Short, so that a test does not wait for the real thirty seconds.
const PATIENCE: Duration = Duration::from_millis(200);

/// An identifier, as EvoMix makes them.
fn identifier(number: u32) -> String {
    format!("{number:0>32}")
}

/// A record of a picture that has a copy.
fn picture(id: &str) -> Attachment {
    Attachment {
        id: id.to_owned(),
        kind: AttachmentKind::Picture,
        name: format!("{id}.png"),
        path: None,
        size: Some(1),
        modified: None,
        copy: Some(AttachmentCopy {
            file: format!("{id}.png"),
            converted: false,
        }),
    }
}

/// A database with these records as drafts, and their copies, opened with this much patience.
async fn with_records(ids: &[String], patience: Duration) -> Tried<(TempDir, Store, Attachments)> {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    for id in ids {
        store.add_attachment(&picture(id)).await?;
    }
    let attachments = Attachments::open_with(&store, patience).await?;
    for id in ids {
        let copy = attachments.folder.join(id);
        fs::create_dir_all(&copy)?;
        fs::write(copy.join(format!("{id}.png")), b"picture")?;
    }
    Ok((folder, store, attachments))
}

#[tokio::test]
async fn a_removal_held_past_its_limit_is_reported_and_finishes_later() -> Tried {
    let (_folder, _store, attachments) = with_records(&[], PATIENCE).await?;
    let id = identifier(1);
    let copy = attachments.folder.join(&id);
    fs::create_dir_all(&copy)?;
    let (release, held) = mpsc::channel::<()>();
    // Like a disk that does not answer until the test lets it.
    let work = move |folder: &Path, id: &str| {
        let _ = held.recv();
        fs::remove_dir_all(folder.join(id)).map_err(|error| StoreError::failed(folder, error))
    };

    let deadline = Instant::now() + PATIENCE;
    let call = attachments.delete_with(&id, deadline, work);
    let outcome = timeout(Duration::from_secs(5), call).await;
    let _ = release.send(());
    let outcome = outcome.map_err(|_| "the call kept waiting for the disk past its limit")?;

    assert!(
        matches!(outcome, Err(StoreError::Removal { .. })),
        "{outcome:?}"
    );
    for _ in 0..500 {
        if !copy.exists() {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !copy.exists(),
        "the removal goes on after the call has given up"
    );
    Ok(())
}

#[tokio::test]
async fn removals_that_get_no_disk_in_time_do_not_begin() -> Tried {
    let ids: Vec<String> = (1..=3).map(identifier).collect();
    let (_folder, store, attachments) = with_records(&ids, PATIENCE).await?;

    // All 64 places for disks are taken, as if 64 disks did not answer. Each holder waits until its
    // sender is dropped, which also happens when an assertion below fails.
    let (started, mut holding) = queue::unbounded_channel();
    let mut releases = Vec::new();
    for _ in 0..64 {
        let (release, held) = mpsc::channel::<()>();
        releases.push(release);
        let (disks, started) = (attachments.disks.clone(), started.clone());
        let far = Instant::now() + Duration::from_secs(600);
        tokio::spawn(async move {
            disks
                .ask(far, move || {
                    let _ = started.send(());
                    let _ = held.recv();
                })
                .await
        });
    }
    let taken = timeout(WAIT, async {
        for _ in 0..64 {
            holding.recv().await;
        }
    })
    .await;
    assert!(taken.is_ok(), "the 64 places for disks were not all taken");

    let failed = timeout(WAIT, attachments.keep_only(&[]))
        .await
        .map_err(|_| "the removals kept waiting for a disk past their limit")?;
    let mut named: Vec<_> = failed.iter().map(|left| left.attachment.clone()).collect();
    named.sort();
    let expected: Vec<_> = ids.iter().cloned().map(Some).collect();
    assert_eq!(named, expected, "{failed:?}");
    assert!(
        failed
            .iter()
            .all(|left| matches!(left.reason, StoreError::Removal { .. })),
        "{failed:?}"
    );
    // Nothing began, so every copy is still there.
    for id in &ids {
        assert!(attachments.folder.join(id).is_dir(), "{id}");
    }

    // The disks answer after all, and the next start removes what is left.
    drop(releases);
    let next = Attachments::open(&store).await?;
    let left = timeout(WAIT, next.keep_only(&[]))
        .await
        .map_err(|_| "the next start kept waiting for a disk")?;
    assert!(left.is_empty(), "{left:?}");
    assert!(fs::read_dir(&next.folder)?.next().is_none());
    Ok(())
}

/// A removal that never ends, as a disk that never answers would make it.
fn never_ends() -> Removal {
    Box::pin(std::future::pending::<Result<(), StoreError>>())
}

/// A removal that ends at once, after a moment.
fn ends_soon() -> Removal {
    Box::pin(async {
        sleep(Duration::from_millis(1)).await;
        Ok::<(), StoreError>(())
    })
}

#[tokio::test]
async fn a_removal_that_does_not_end_does_not_hold_up_the_others() -> Tried {
    let folder = tempfile::tempdir()?;
    let (hanging, quick) = (identifier(1), identifier(2));
    let removals = vec![(hanging.clone(), never_ends()), (quick, ends_soon())];

    let deadline = Instant::now() + PATIENCE;
    let uncleaned = timeout(WAIT, settle(folder.path(), deadline, removals)).await?;

    let named: Vec<_> = uncleaned
        .iter()
        .map(|left| left.attachment.clone())
        .collect();
    assert_eq!(named, [Some(hanging)], "{uncleaned:?}");
    Ok(())
}

#[tokio::test]
async fn a_folder_that_does_not_answer_is_reported_in_time() -> Tried {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    let copies = folder.path().join("attachments");
    fs::create_dir_all(&copies)?;
    let disks = Disks::new();
    // All 64 places for disks are taken, as if 64 disks did not answer.
    let _all = disks.threads.clone().acquire_many_owned(64).await?;

    let deadline = Instant::now() + PATIENCE;
    let found = timeout(WAIT, Leftovers::find(&store, &copies, &disks, deadline)).await??;

    assert!(
        found.copies.is_err(),
        "the copies were listed without a place for their disk"
    );
    Ok(())
}
