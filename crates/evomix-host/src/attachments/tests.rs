use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

use evomix_protocol::AttachmentKind;
use tokio::task::yield_now;
use tokio::time::{advance, pause, sleep};

use super::convert::Foreign;
use super::*;

#[tokio::test]
async fn a_read_that_waits_for_a_place_gives_up_after_thirty_seconds()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    let attachments = Attachments::open(&store).await?;
    fs::create_dir_all(&attachments.folder)?;
    // From here on, only the test moves the clock.
    pause();
    let mut disks = Vec::new();
    let mut waiting = Vec::new();
    for _ in 0..4 {
        let (disk, answer) = mpsc::channel::<()>();
        disks.push(disk);
        let attachments = attachments.clone();
        waiting.push(tokio::spawn(async move {
            let copies = attachments.folder.clone();
            let work = move || {
                let copy = tempfile::tempdir_in(copies).map_err(AttachError::Copy)?;
                let _ = answer.recv();
                Ok(copy)
            };
            attachments.read(work).await
        }));
    }
    let (release_next, next_waits) = mpsc::channel::<()>();
    let next = {
        let attachments = attachments.clone();
        tokio::spawn(async move {
            let work = move || -> Result<&'static str, AttachError> {
                let _ = next_waits.recv();
                Ok("its content")
            };
            attachments.read(work).await
        })
    };
    while fs::read_dir(&attachments.folder)?.count() < 4 {
        yield_now().await;
    }

    advance(Duration::from_secs(29)).await;
    // Whatever can go on does so in this time, which is not that of the clock.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }
    assert!(!next.is_finished(), "all places are taken");
    advance(Duration::from_secs(2)).await;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }
    // The read gave up at thirty seconds, although its work still waits.
    assert!(next.is_finished(), "the read gave up at thirty seconds");
    let waited = next.await?;
    assert!(matches!(waited, Err(AttachError::Slow)), "{waited:?}");
    for result in waiting {
        assert!(matches!(result.await?, Err(AttachError::Slow)));
    }
    // The disks answer after all, and nobody waits for the copies any more.
    drop(disks);
    drop(release_next);
    while fs::read_dir(&attachments.folder)?.count() > 0 {
        yield_now().await;
    }
    Ok(())
}

#[tokio::test]
async fn a_picture_waits_for_the_two_before_it() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    let attachments = Attachments::open(&store).await?;
    let two = attachments.converters.clone().acquire_many_owned(2).await?;
    let taken = Taken {
        attachment: Attachment {
            id: "a".to_owned(),
            kind: AttachmentKind::Picture,
            name: "photo.heic".to_owned(),
            path: None,
            size: None,
            modified: None,
            copy: None,
        },
        folder: None,
        foreign: Some(Foreign {
            original: folder.path().join("nothing"),
            made: folder.path().join("photo.jpg"),
            format: "jpeg",
            shrinks: false,
        }),
    };

    let keeping = tokio::spawn(async move { attachments.keep(&taken).await });

    sleep(Duration::from_millis(100)).await;
    assert!(!keeping.is_finished());
    drop(two);
    assert!(keeping.await?.is_err(), "there is nothing to convert");
    Ok(())
}

#[tokio::test]
async fn a_late_place_keeps_the_time_of_its_call() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    let attachments = Attachments::open(&store).await?;
    // From here on, only the test moves the clock.
    pause();
    let begun = Arc::new(AtomicUsize::new(0));
    let mut releases = Vec::new();
    let mut first_four = Vec::new();
    for _ in 0..4 {
        let (release, wait) = mpsc::channel::<()>();
        releases.push(release);
        let (attachments, begun) = (attachments.clone(), begun.clone());
        first_four.push(tokio::spawn(async move {
            let work = move || -> Result<(), AttachError> {
                begun.fetch_add(1, Ordering::SeqCst);
                let _ = wait.recv();
                Ok(())
            };
            attachments.read(work).await
        }));
    }
    while begun.load(Ordering::SeqCst) < 4 {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }

    // The late read is called now, so its thirty seconds start now.
    let (hold, held) = mpsc::channel::<()>();
    let called = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let late = {
        let (attachments, called, started) = (attachments.clone(), called.clone(), started.clone());
        tokio::spawn(async move {
            called.store(true, Ordering::SeqCst);
            let work = move || -> Result<(), AttachError> {
                started.store(true, Ordering::SeqCst);
                let _ = held.recv();
                Ok(())
            };
            attachments.read(work).await
        })
    };
    while !called.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }

    advance(Duration::from_secs(29)).await;
    for release in releases {
        let _ = release.send(());
    }
    // The late read gets its place after only one of the four returns, so wait for all four.
    while !started.load(Ordering::SeqCst) || !first_four.iter().all(|read| read.is_finished()) {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }

    // The thirty seconds count from the call, not from the place.
    advance(Duration::from_millis(1_500)).await;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }
    assert!(
        late.is_finished(),
        "the read is over thirty seconds after its call"
    );
    let waited = late.await?;
    drop(hold);
    assert!(matches!(waited, Err(AttachError::Slow)), "{waited:?}");
    for read in first_four {
        let outcome = read.await?;
        assert!(outcome.is_ok(), "{outcome:?}");
    }
    Ok(())
}

#[tokio::test]
async fn three_hung_disks_leave_the_fourth_file_its_place() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    let attachments = Attachments::open(&store).await?;
    // From here on, only the test moves the clock.
    pause();
    let begun = Arc::new(AtomicUsize::new(0));
    let mut disks = Vec::new();
    let mut waiting = Vec::new();
    for _ in 0..3 {
        let (disk, answer) = mpsc::channel::<()>();
        disks.push(disk);
        let (attachments, begun) = (attachments.clone(), begun.clone());
        waiting.push(tokio::spawn(async move {
            let work = move || -> Result<(), AttachError> {
                begun.fetch_add(1, Ordering::SeqCst);
                let _ = answer.recv();
                Ok(())
            };
            attachments.read(work).await
        }));
    }
    while begun.load(Ordering::SeqCst) < 3 {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }

    let next = {
        let attachments = attachments.clone();
        tokio::spawn(async move { attachments.read(|| Ok("its content")).await })
    };
    // The clock stands still, and the fourth read finishes on its own threads.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }
    assert!(
        next.is_finished(),
        "the fourth file has a place, and gets it at once"
    );
    assert_eq!(next.await??, "its content");
    drop(disks);
    for read in waiting {
        assert!(read.await?.is_ok());
    }
    Ok(())
}
