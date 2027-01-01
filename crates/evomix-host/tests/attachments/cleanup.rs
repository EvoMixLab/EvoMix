use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};

use evomix_host::{AttachError, Source, StoreError};

use crate::TestResult;
use crate::support::{Computer, added, assert_left, png, sent};

/// One draft of a picture and one of a text file, then the folder of the copies is a link.
#[tokio::test]
async fn a_link_in_place_of_the_copies_stops_attaching_and_keeps_what_is_behind_it() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let picture = added(&computer, &host, "login.png").await?;
    let notes = computer.file("notes.md", b"# Notes")?;
    let text = host.attach(Source::Path(notes)).await?.id;
    let elsewhere = computer.path("elsewhere");
    fs::rename(computer.attachments(), &elsewhere)?;
    symlink(&elsewhere, computer.attachments())?;

    let other = computer.file("other.png", &png(3, 2))?;
    let refused = host.attach(Source::Path(other)).await;
    assert!(matches!(refused, Err(AttachError::Link)), "{refused:?}");

    let removed = host.detach(&picture).await;
    assert!(
        matches!(removed, Err(StoreError::Removal { .. })),
        "{removed:?}"
    );
    host.detach(&text).await?;
    assert!(computer.records().await?.is_empty());
    host.close().await;

    let host = computer.host().await?;
    let left = host.keep_attachments(&[]).await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].attachment, None);
    assert!(
        matches!(left[0].reason, StoreError::Leftovers(_)),
        "{left:?}"
    );
    assert!(elsewhere.join(&picture).is_dir());
    Ok(())
}

/// The same, but the link points to nothing.
#[tokio::test]
async fn a_dangling_link_in_place_of_the_copies_stops_attaching_and_removing() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let picture = added(&computer, &host, "login.png").await?;
    let notes = computer.file("notes.md", b"# Notes")?;
    let text = host.attach(Source::Path(notes)).await?.id;
    fs::remove_dir_all(computer.attachments())?;
    symlink(computer.path("nothing"), computer.attachments())?;

    let other = computer.file("other.png", &png(3, 2))?;
    let refused = host.attach(Source::Path(other)).await;
    assert!(matches!(refused, Err(AttachError::Link)), "{refused:?}");

    let removed = host.detach(&picture).await;
    assert!(
        matches!(removed, Err(StoreError::Removal { .. })),
        "{removed:?}"
    );
    host.detach(&text).await?;
    host.close().await;

    let host = computer.host().await?;
    let left = host.keep_attachments(&[]).await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].attachment, None);
    assert!(
        matches!(left[0].reason, StoreError::Leftovers(_)),
        "{left:?}"
    );
    Ok(())
}

/// Something that is no identifier can never name a draft, so nothing may be removed for it.
#[tokio::test]
async fn an_identifier_that_is_no_identifier_is_reported_and_removes_nothing() -> TestResult {
    let computer = Computer::new()?;
    let earlier = computer.host().await?;
    let draft = added(&computer, &earlier, "a.png").await?;
    earlier.close().await;
    let host = computer.host().await?;

    for ids in [vec!["unknown".to_owned()], vec![draft.to_uppercase()]] {
        let left = host.keep_attachments(&ids).await;
        assert_eq!(left.len(), 1, "{ids:?}: {left:?}");
        assert_eq!(left[0].attachment, None);
        assert!(
            matches!(left[0].reason, StoreError::Leftovers(_)),
            "{left:?}"
        );
        assert_left(&computer, &[&draft]).await?;
    }
    Ok(())
}

/// An identifier that names no draft is no reason to report anything, and the drafts go.
#[tokio::test]
async fn an_identifier_that_no_draft_has_removes_every_other_draft() -> TestResult {
    let computer = Computer::new()?;
    let earlier = computer.host().await?;
    added(&computer, &earlier, "a.png").await?;
    added(&computer, &earlier, "b.png").await?;
    earlier.close().await;
    let host = computer.host().await?;

    let left = host.keep_attachments(&["0".repeat(32)]).await;
    assert!(left.is_empty(), "{left:?}");
    assert_left(&computer, &[]).await
}

/// What was sent after the host opened stays, what is made after it stays, and a deleted session
/// takes its copy along.
#[tokio::test]
async fn a_draft_sent_or_made_after_opening_stays_and_a_deleted_session_takes_its_copy()
-> TestResult {
    let computer = Computer::new()?;
    let earlier = computer.host().await?;
    let old = added(&computer, &earlier, "a.png").await?;
    earlier.close().await;
    let host = computer.host().await?;
    sent(&computer, &old, "s").await?;
    let new = added(&computer, &host, "b.png").await?;
    let gone = added(&computer, &host, "c.png").await?;
    sent(&computer, &gone, "g").await?;
    computer
        .sql("DELETE FROM session WHERE id = 'g'".to_owned())
        .await?;

    assert!(host.keep_attachments(&[]).await.is_empty());
    assert_left(&computer, &[&old, &new]).await
}

/// A folder that nobody may read does not stop the start, but cleaning says why it left it.
#[tokio::test]
async fn a_folder_that_cannot_be_read_is_reported_by_cleaning() -> TestResult {
    let computer = Computer::new()?;
    fs::create_dir(computer.attachments())?;
    fs::set_permissions(computer.attachments(), Permissions::from_mode(0o000))?;
    if fs::read_dir(computer.attachments()).is_ok() {
        eprintln!("skipped, because this account may read everywhere");
        return Ok(());
    }

    let host = computer.host().await?;
    let cleaned = host.clean_attachments().await;

    fs::set_permissions(computer.attachments(), Permissions::from_mode(0o700))?;
    assert_eq!(cleaned.len(), 1, "{cleaned:?}");
    assert_eq!(cleaned[0].attachment, None);
    assert!(
        matches!(cleaned[0].reason, StoreError::Leftovers(_)),
        "{cleaned:?}"
    );
    Ok(())
}

/// A table that disappears after the start is reported by cleaning, and one that is gone before the
/// start stops it.
#[tokio::test]
async fn a_table_that_cannot_be_read_is_reported_by_cleaning_or_stops_the_start() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    computer.sql("DROP TABLE attachment".to_owned()).await?;
    let cleaned = host.clean_attachments().await;
    assert_eq!(cleaned.len(), 1, "{cleaned:?}");
    assert_eq!(cleaned[0].attachment, None);
    assert!(
        matches!(cleaned[0].reason, StoreError::Leftovers(_)),
        "{cleaned:?}"
    );
    host.close().await;

    assert!(computer.host().await.is_err());
    Ok(())
}
