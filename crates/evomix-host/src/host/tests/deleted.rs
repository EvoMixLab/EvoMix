use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::slice::from_ref;

use super::*;

/// Opens the host on a disk that has less room than this.
async fn open_with(folder: &TempDir, spare: u64) -> Result<Host, StoreError> {
    let database = folder.path().join("sessions.db");
    Host::open_with(&database, Path::new("/bin/sh"), spare).await
}

fn new(attachments: &[Attachment]) -> NewSession {
    NewSession {
        id: session(),
        agent: AgentKind::Codex,
        folder: "/code".into(),
        model: None,
        message: MessageId("m".to_owned()),
        text: "Fix the login".to_owned(),
        attachments: attachments.iter().map(|it| it.id.clone()).collect(),
    }
}

async fn attach(host: &Host) -> Result<Attachment, AttachError> {
    let (name, bytes) = ("notes.txt".to_owned(), b"notes".to_vec());
    host.attach(Source::Data { name, bytes }).await
}

#[tokio::test]
async fn a_deleted_session_does_not_come_back() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    journal(&host).await?.end(vec![Event::Stopped]).await;
    let session = session();
    let mut read = pin!(host.events_after(&session, 2));
    assert_waits(read.as_mut()).await;

    host.store.delete(&session).await?;

    assert_eq!(in_time(read).await?, Err(StoreError::Gone));
    let again = in_time(host.events_after(&session, 0)).await?;
    assert_eq!(again, Err(StoreError::Gone));
    let asked = host.request(&session, 1).await;
    assert_eq!(asked.err(), Some(StoreError::Gone));
    let sent = host.send(&session, MessageId("n".to_owned()), "Go on", &[]);
    let sent = in_time(sent).await?;
    assert!(
        matches!(sent, Err(SendError::Store(StoreError::Gone))),
        "{sent:?}"
    );
    // The app can ask once more when it did not get the answer.
    let started = in_time(host.start(new(&[]))).await?;
    assert!(
        matches!(started, Err(StartError::Store(StoreError::Gone))),
        "{started:?}"
    );
    assert_eq!(host.sessions_after(0).await.sessions, []);
    Ok(())
}

#[tokio::test]
async fn whoever_reads_a_session_that_an_earlier_host_has_deleted_learns_that() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    journal(&host).await?.end(vec![Event::Stopped]).await;
    let session = session();
    host.store.delete(&session).await?;
    host.close().await;

    let host = open(&folder).await?;

    let waiting = in_time(host.events_after(&session, 2)).await?;
    assert_eq!(waiting, Err(StoreError::Gone));
    let earlier = host.events_before(&session, 2).await;
    assert_eq!(earlier, Err(StoreError::Gone));
    assert_eq!(host.event(&session, 1).await, Err(StoreError::Gone));
    let asked = host.request(&session, 1).await;
    assert_eq!(asked.err(), Some(StoreError::Gone));
    Ok(())
}

#[tokio::test]
async fn without_room_the_app_starts_and_says_what_it_needs() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    journal(&host).await?.end(vec![Event::Stopped]).await;
    host.store.delete(&session()).await?;
    host.close().await;
    let size = fs::metadata(folder.path().join("sessions.db"))?.len();
    let spare = u64::MAX / 2;

    let host = open_with(&folder, spare).await?;

    let Some(TracesError::NoRoom { needed, free }) = host.traces() else {
        return Err(format!("{:?}", host.traces()).into());
    };
    assert_eq!(*needed, 2 * size + spare);
    assert!((1..spare).contains(free), "{free}");
    let other = SessionId("other".to_owned());
    let new = NewSession {
        id: other,
        ..new(&[])
    };
    let journal = Journal::create(&host.store, &new, Vec::new()).await?;
    journal.end(vec![Event::Stopped]).await;
    host.close().await;

    let host = open(&folder).await?;
    assert_eq!(host.traces(), None);
    assert!(!host.store.has_traces().await?);
    assert_eq!(host.sessions_after(0).await.sessions.len(), 1);
    Ok(())
}

/// The record of a copy has its name, so it leaves traces like a session.
#[tokio::test]
async fn a_record_that_goes_later_leaves_traces_again() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let sent = attach(&host).await?;
    let copies = folder.path().join("attachments");
    let journal = Journal::create(&host.store, &new(from_ref(&sent)), vec![sent.clone()]).await?;
    journal.end(vec![Event::Stopped]).await;
    host.store.delete(&session()).await?;
    host.close().await;
    fs::set_permissions(copies.join(&sent.id), Permissions::from_mode(0o500))?;

    let host = open(&folder).await?;
    assert_eq!(host.traces(), None);
    let left = host.keep_attachments(&[]).await;
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(!host.store.has_traces().await?, "the record is still there");
    fs::set_permissions(copies.join(&sent.id), Permissions::from_mode(0o700))?;
    assert_eq!(host.keep_attachments(&[]).await, []);
    assert!(host.store.has_traces().await?);
    host.close().await;

    let host = open(&folder).await?;
    assert!(!host.store.has_traces().await?);
    // Whoever takes something out of a message deletes no session.
    let draft = attach(&host).await?;
    host.detach(&draft.id).await?;
    assert!(!host.store.has_traces().await?);
    // A draft that is missing at the next start can have been one of a deleted session.
    attach(&host).await?;
    host.close().await;
    let host = open(&folder).await?;
    assert_eq!(host.keep_attachments(&[]).await, []);
    assert!(host.store.has_traces().await?);
    Ok(())
}
