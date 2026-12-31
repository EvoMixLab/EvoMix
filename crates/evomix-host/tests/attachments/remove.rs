use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::future::{Future, poll_fn};
use std::os::unix::fs::PermissionsExt;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use evomix_host::{Host, Source, StoreError};
use tokio::task::yield_now;
use tokio::time::{sleep, timeout};

use crate::TestResult;
use crate::support::{Computer, png};

/// Adds a picture with this name, and returns the identifier of the attachment.
async fn added(computer: &Computer, host: &Host, name: &str) -> TestResult<String> {
    let path = computer.file(name, &png(3, 2))?;
    Ok(host.attach(Source::Path(path)).await?.id)
}

/// Stores a session, as if this attachment had been sent in it.
async fn sent(computer: &Computer, attachment: &str, session: &str) -> TestResult {
    let statements = format!(
        "INSERT INTO session (id, agent, folder, running) VALUES ('{session}', 'codex', x'2f', 0); \
         UPDATE attachment SET session = '{session}', sent = 1 WHERE id = '{attachment}';"
    );
    computer.sql(statements).await
}

/// Exactly these have a copy and a record.
async fn assert_left(computer: &Computer, ids: &[&String]) -> TestResult {
    let ids: BTreeSet<String> = ids.iter().map(ToString::to_string).collect();
    assert_eq!(computer.kept()?, ids);
    assert_eq!(computer.records().await?, ids);
    Ok(())
}

#[tokio::test]
async fn what_is_taken_out_is_gone() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let id = added(&computer, &host, "login.png").await?;
    let other = added(&computer, &host, "other.png").await?;

    host.detach(&id).await?;

    assert_left(&computer, &[&other]).await?;
    assert_eq!(fs::read(computer.path("login.png"))?, png(3, 2));
    for unknown in [id.as_str(), "", "..", "../../files"] {
        host.detach(unknown).await?;
    }
    assert!(computer.path("login.png").exists());
    assert_left(&computer, &[&other]).await
}

#[tokio::test]
async fn what_was_sent_stays() -> TestResult {
    let computer = Computer::new()?;
    let earlier = computer.host().await?;
    let id = added(&computer, &earlier, "login.png").await?;
    earlier.close().await;
    let host = computer.host().await?;
    // It was a draft when this host opened.
    sent(&computer, &id, "s").await?;

    host.detach(&id).await?;
    host.keep_attachments(&[]).await?;

    assert_left(&computer, &[&id]).await
}

#[tokio::test]
async fn drafts_keep_theirs() -> TestResult {
    let computer = Computer::new()?;
    let earlier = computer.host().await?;
    let draft = added(&computer, &earlier, "a.png").await?;
    let first = added(&computer, &earlier, "b.png").await?;
    let second = added(&computer, &earlier, "c.png").await?;
    earlier.close().await;
    let host = computer.host().await?;
    let new = added(&computer, &host, "d.png").await?;
    assert_left(&computer, &[&draft, &first, &second, &new]).await?;

    host.keep_attachments(&[draft.clone(), "unknown".to_owned()])
        .await?;

    assert_left(&computer, &[&draft, &new]).await
}

#[tokio::test]
async fn a_deleted_session_takes_its_copies_along() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let first = added(&computer, &host, "a.png").await?;
    let second = added(&computer, &host, "b.png").await?;
    let third = added(&computer, &host, "c.png").await?;
    let draft = added(&computer, &host, "d.png").await?;
    for (id, session) in [(&first, "s1"), (&second, "s2"), (&third, "s3")] {
        sent(&computer, id, session).await?;
    }

    let deletes =
        |session: &str| computer.sql(format!("DELETE FROM session WHERE id = '{session}'"));
    deletes("s1").await?;
    assert_left(&computer, &[&first, &second, &third, &draft]).await?;
    host.clean_attachments().await?;
    assert_left(&computer, &[&second, &third, &draft]).await?;

    deletes("s2").await?;
    host.keep_attachments(&[]).await?;
    assert_left(&computer, &[&third, &draft]).await
}

/// Neither what was never sent nor what belongs to a deleted session.
#[tokio::test]
async fn a_copy_that_cannot_be_removed_holds_nothing_else_up() -> TestResult {
    let computer = Computer::new()?;
    let earlier = computer.host().await?;
    let mut ids = BTreeSet::new();
    for number in 0..6 {
        ids.insert(added(&computer, &earlier, &format!("{number}.png")).await?);
    }
    let ids: Vec<String> = ids.into_iter().collect();
    for (id, session) in ids[3..].iter().zip(["s3", "s4", "s5"]) {
        sent(&computer, id, session).await?;
    }
    computer.sql("DELETE FROM session".to_owned()).await?;
    earlier.close().await;
    // They come first, and nobody may remove what is in them.
    let stuck = [&ids[0], &ids[3]];
    let rights = |mode: u32| {
        let folder = |id: &&String| computer.attachments().join(id);
        let change = |folder| fs::set_permissions(folder, Permissions::from_mode(mode));
        stuck.iter().map(folder).try_for_each(change)
    };
    rights(0o500)?;
    if fs::write(computer.attachments().join(stuck[0]).join("test"), "").is_ok() {
        eprintln!("skipped, because this account may write everywhere");
        return Ok(());
    }

    let host = computer.host().await?;
    let failed = host.keep_attachments(&[]).await;

    rights(0o700)?;
    assert!(
        matches!(failed, Err(StoreError::Failed { .. })),
        "{failed:?}"
    );
    assert_eq!(computer.kept()?, stuck.map(Clone::clone).into());
    // A deleted session is only forgotten when nothing is left of it.
    assert_eq!(computer.records().await?, [ids[3].clone()].into());
    host.close().await;

    let next = computer.host().await?;
    next.keep_attachments(&[]).await?;
    assert_left(&computer, &[]).await
}

#[tokio::test]
async fn what_a_crash_has_left_goes_at_the_next_start() -> TestResult {
    let computer = Computer::new()?;
    computer.host().await?.close().await;
    let crashed = "0123456789abcdef0123456789abcdef";
    let others = [
        "my pictures",
        "0123456789abcdef",
        "0123456789ABCDEF0123456789ABCDEF.old",
    ];
    for name in others.into_iter().chain([crashed]) {
        let folder = computer.attachments().join(name);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("login.png"), png(3, 2))?;
    }
    let files = [".DS_Store", "fedcba9876543210fedcba9876543210"];
    for name in files {
        fs::write(computer.attachments().join(name), "")?;
    }

    let host = computer.host().await?;
    assert!(computer.kept()?.contains(crashed));
    host.keep_attachments(&[]).await?;

    let left: BTreeSet<_> = others.into_iter().chain(files).map(str::to_owned).collect();
    assert_eq!(computer.kept()?, left);
    Ok(())
}

#[tokio::test]
async fn a_record_without_a_copy_can_be_removed() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let ids = [
        added(&computer, &host, "a.png").await?,
        added(&computer, &host, "b.png").await?,
    ];
    for id in &ids {
        fs::remove_dir_all(computer.attachments().join(id))?;
    }
    sent(&computer, &ids[1], "s").await?;
    computer.sql("DELETE FROM session".to_owned()).await?;

    host.detach(&ids[0]).await?;
    host.clean_attachments().await?;

    assert_left(&computer, &[]).await
}

#[tokio::test]
async fn a_caller_that_stops_waiting_leaves_no_copy_behind() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    for turns in (0..6).cycle().take(24) {
        let id = added(&computer, &host, "login.png").await?;
        let mut removing = pin!(host.detach(&id));
        let _ = poll_fn(|context| Poll::Ready(removing.as_mut().poll(context))).await;
        for _ in 0..turns {
            yield_now().await;
        }
    }

    let gone = async {
        while !(computer.records().await?.is_empty() && computer.kept()?.is_empty()) {
            sleep(Duration::from_millis(10)).await;
        }
        TestResult::Ok(())
    };
    timeout(Duration::from_secs(30), gone).await?
}
