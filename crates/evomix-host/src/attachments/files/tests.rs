use std::fs::File;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::SystemTime;

use evomix_protocol::AttachmentCopy;
use tempfile::TempDir;
use tokio::task::yield_now;
use tokio::time::{advance, pause};

use super::*;

type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The disk of a person, with the copies that EvoMix has made.
struct Disk {
    root: PathBuf,
    files: Files,
    _folder: TempDir,
}

impl Disk {
    fn new() -> Tried<Self> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().canonicalize()?;
        for name in ["own", "temporary", "copies"] {
            fs::create_dir(root.join(name))?;
        }
        let temporary = [root.join("temporary")];
        Ok(Self {
            files: Files::new(root.join("copies").into(), temporary.into()),
            root,
            _folder: folder,
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn text(&self, name: &str) -> String {
        self.path(name).display().to_string()
    }

    /// Writes this file, and adds it as `attach` does. Its copy is `copies/<ending>/copy.png`.
    fn picture(&self, name: &str) -> Tried<Attachment> {
        let path = self.path(name);
        fs::create_dir_all(path.parent().ok_or("it has no folder")?)?;
        fs::write(&path, "its pixels")?;
        let about = fs::metadata(&path)?;
        let picture = self.data(AttachmentKind::Picture, "copy.png")?;
        Ok(Attachment {
            path: Some(path.display().to_string()),
            size: Some(about.len()),
            modified: modified(&about),
            ..picture
        })
    }

    /// Something of which EvoMix has only its own copy.
    fn data(&self, kind: AttachmentKind, copy: &str) -> Tried<Attachment> {
        fs::create_dir_all(self.path("copies/a1"))?;
        fs::write(self.path("copies/a1").join(copy), "its pixels")?;
        Ok(Attachment {
            id: "a1".to_owned(),
            kind,
            name: "Pasted".to_owned(),
            path: None,
            size: Some(10),
            modified: None,
            copy: Some(AttachmentCopy {
                file: copy.to_owned(),
                converted: false,
            }),
        })
    }

    /// A file or folder of the person, which does not have to be there.
    fn only_the_path(&self, kind: AttachmentKind, name: &str) -> Attachment {
        Attachment {
            id: "b2".to_owned(),
            kind,
            name: name.to_owned(),
            path: Some(self.text(name)),
            size: None,
            modified: None,
            copy: None,
        }
    }

    async fn chosen(&self, attachments: &[Attachment]) -> Vec<Part> {
        let mut parts = self.files.clone().choose(vec![attachments.to_vec()]).await;
        parts.pop().unwrap_or_default()
    }

    fn copy(&self) -> Part {
        Part::Picture(self.text("copies/a1/copy.png"))
    }
}

#[tokio::test]
async fn a_picture_goes_with_its_own_path_or_as_its_copy() -> Tried {
    type Change = fn(&Path) -> io::Result<()>;
    let nothing: Change = |_| Ok(());
    let touched: Change = |path| {
        File::options()
            .write(true)
            .open(path)?
            .set_modified(SystemTime::UNIX_EPOCH)
    };
    for (name, change, is_own) in [
        ("own/login.png", nothing, true),
        ("own/LOGIN.PNG", nothing, true),
        ("own/a b/logo@2x.jpeg", nothing, true),
        (
            "own/login.png",
            |path| fs::write(path, "longer than before"),
            false,
        ),
        // Another picture of the same size.
        ("own/login.png", touched, false),
        ("own/login.png", |path| fs::remove_file(path), false),
        // macOS can remove it before the agent has read it.
        ("temporary/items/login.png", nothing, false),
        ("own/x @b/login.png", nothing, false),
        ("own/a\\b.png", nothing, false),
        ("own/login", nothing, false),
        ("own/login.bmp", nothing, false),
    ] {
        let disk = Disk::new()?;
        let picture = disk.picture(name)?;
        change(&disk.path(name))?;

        let expected = if is_own {
            Part::Picture(disk.text(name))
        } else {
            disk.copy()
        };
        assert_eq!(disk.chosen(&[picture]).await, [expected], "{name}");
    }

    let disk = Disk::new()?;
    let pasted = disk.data(AttachmentKind::Picture, "copy.png")?;
    assert_eq!(disk.chosen(&[pasted]).await, [disk.copy()]);
    Ok(())
}

#[tokio::test]
async fn a_folder_never_goes_as_a_picture() -> Tried {
    let disk = Disk::new()?;
    let picture = disk.picture("own/login.png")?;
    let path = disk.path("own/login.png");
    fs::remove_file(&path)?;
    fs::create_dir(&path)?;
    // Not even if it has the size and the time of the picture.
    let about = fs::metadata(&path)?;
    let picture = Attachment {
        size: Some(about.len()),
        modified: modified(&about),
        ..picture
    };

    assert_eq!(disk.chosen(&[picture]).await, [disk.copy()]);
    Ok(())
}

#[tokio::test]
async fn a_converted_picture_goes_with_its_original() -> Tried {
    let disk = Disk::new()?;
    let mut photo = disk.picture("own/photo.png")?;
    photo.copy = photo.copy.map(|copy| AttachmentCopy {
        converted: true,
        ..copy
    });

    let original = Part::File(disk.text("own/photo.png"));
    let both = disk.chosen(std::slice::from_ref(&photo)).await;
    assert_eq!(both, [disk.copy(), original]);

    fs::remove_file(disk.path("own/photo.png"))?;
    assert_eq!(disk.chosen(&[photo]).await, [disk.copy()]);
    Ok(())
}

#[tokio::test]
async fn pictures_come_before_files_and_folders() -> Tried {
    let disk = Disk::new()?;
    let attachments = [
        // The agent says that it finds nothing there.
        disk.only_the_path(AttachmentKind::File, "own/gone.pdf"),
        disk.picture("own/1.png")?,
        disk.only_the_path(AttachmentKind::Folder, "own"),
        disk.picture("own/2.png")?,
        disk.data(AttachmentKind::File, "Pasted text.txt")?,
    ];

    let parts = disk.chosen(&attachments).await;

    let expected = [
        Part::Picture(disk.text("own/1.png")),
        Part::Picture(disk.text("own/2.png")),
        Part::File(disk.text("own/gone.pdf")),
        Part::File(format!("{}/", disk.text("own"))),
        Part::File(disk.text("copies/a1/Pasted text.txt")),
    ];
    assert_eq!(parts, expected);
    Ok(())
}

#[tokio::test]
async fn each_message_gets_its_own_parts() -> Tried {
    let disk = Disk::new()?;
    let picture = disk.picture("own/1.png")?;
    let messages = vec![vec![picture.clone()], Vec::new(), vec![picture]];

    let parts = disk.files.clone().choose(messages).await;

    let own = || vec![Part::Picture(disk.text("own/1.png"))];
    assert_eq!(parts, [own(), Vec::new(), own()]);
    Ok(())
}

#[tokio::test]
async fn what_has_gone_cannot_be_sent() -> Tried {
    let disk = Disk::new()?;
    let picture = disk.picture("own/login.png")?;
    let pasted = disk.data(AttachmentKind::File, "Pasted text.txt")?;
    let notes = disk.only_the_path(AttachmentKind::File, "own/notes.txt");
    let design = disk.only_the_path(AttachmentKind::Folder, "own/design");
    let all = [
        picture.clone(),
        pasted.clone(),
        notes.clone(),
        design.clone(),
    ];
    fs::write(disk.path("own/notes.txt"), "")?;
    fs::create_dir(disk.path("own/design"))?;
    assert!(disk.files.are_there(&all).await.is_ok());

    // The copy of a picture is enough.
    fs::remove_file(disk.path("own/login.png"))?;
    assert!(disk.files.are_there(&all).await.is_ok());

    fs::remove_dir(disk.path("own/design"))?;
    fs::write(disk.path("own/design"), "now a file")?;
    fs::remove_file(disk.path("own/notes.txt"))?;
    fs::create_dir(disk.path("own/notes.txt"))?;
    fs::remove_dir_all(disk.path("copies/a1"))?;
    for gone in [picture, pasted, notes, design] {
        let refused = disk.files.are_there(std::slice::from_ref(&gone)).await;
        let is_missing = matches!(
            &refused,
            Err(Unsendable::One { id, reason: AttachError::Missing }) if *id == gone.id
        );
        assert!(is_missing, "{refused:?} for {gone:?}");
    }
    Ok(())
}

#[tokio::test]
async fn a_disk_that_does_not_answer_is_given_two_seconds() -> Tried {
    static ANSWERS: AtomicBool = AtomicBool::new(false);
    /// Otherwise a failed test would wait for the disk.
    struct Answer;
    impl Drop for Answer {
        fn drop(&mut self) {
            ANSWERS.store(true, Ordering::Relaxed);
        }
    }
    let disk = Disk::new()?;
    let _answer = Answer;
    let files = Files {
        look: |path| {
            let is_slow = path.file_stem().is_some_and(|name| name == "slow");
            while is_slow && !ANSWERS.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(1));
            }
            fs::metadata(path)
        },
        ..disk.files.clone()
    };
    let mut photo = disk.picture("own/photo.png")?;
    photo.copy = photo.copy.map(|copy| AttachmentCopy {
        converted: true,
        ..copy
    });
    let attachments = [
        disk.picture("own/1.png")?,
        photo,
        disk.picture("own/slow.png")?,
        disk.only_the_path(AttachmentKind::File, "own/slow.pdf"),
    ];
    fs::remove_file(disk.path("own/photo.png"))?;
    pause();

    let choosing = tokio::spawn(files.clone().choose(vec![attachments.to_vec()]));
    let sending = {
        let attachments = attachments.to_vec();
        tokio::spawn(async move { files.are_there(&attachments).await })
    };
    for (after, is_over) in [(0, false), (1_900, false), (200, true)] {
        advance(Duration::from_millis(after)).await;
        // Whatever can go on does so in this time, which is not that of the clock.
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(1));
            yield_now().await;
        }
        let are_over = [choosing.is_finished(), sending.is_finished()];
        assert_eq!(are_over, [is_over; 2], "after {after} ms more");
    }

    let expected = [
        disk.copy(),
        disk.copy(),
        disk.copy(),
        // Nobody knows whether the original is there.
        Part::File(disk.text("own/photo.png")),
        Part::File(disk.text("own/slow.pdf")),
    ];
    assert_eq!(choosing.await?, [expected]);
    let refused = sending.await?;
    let is_named = matches!(
        &refused,
        Err(Unsendable::One { id, reason: AttachError::Slow }) if id == "b2"
    );
    assert!(is_named, "{refused:?}");
    Ok(())
}

#[tokio::test]
async fn all_disks_together_have_two_seconds() -> Tried {
    static BEGUN: AtomicUsize = AtomicUsize::new(0);
    static ANSWERED: AtomicUsize = AtomicUsize::new(0);
    /// Otherwise a failed test would wait for the disks.
    struct Answer;
    impl Drop for Answer {
        fn drop(&mut self) {
            ANSWERED.store(usize::MAX, Ordering::Relaxed);
        }
    }
    let _answer = Answer;
    let disk = Disk::new()?;
    let files = Files {
        look: |path| {
            let number = BEGUN.fetch_add(1, Ordering::Relaxed);
            while ANSWERED.load(Ordering::Relaxed) <= number {
                thread::sleep(Duration::from_millis(1));
            }
            fs::metadata(path)
        },
        ..disk.files.clone()
    };
    let folder = disk.only_the_path(AttachmentKind::Folder, "own");
    let second = Attachment {
        id: "c3".to_owned(),
        ..folder.clone()
    };
    pause();

    let sending = tokio::spawn(async move { files.are_there(&[folder, second]).await });
    for number in 1..=2 {
        while BEGUN.load(Ordering::Relaxed) < number {
            yield_now().await;
        }
        ANSWERED.store(1, Ordering::Relaxed);
        advance(Duration::from_millis(1_100)).await;
    }
    // Whatever can go on does so in this time, which is not that of the clock.
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }

    assert!(sending.is_finished());
    let refused = sending.await?;
    let is_second = matches!(
        &refused,
        Err(Unsendable::One { id, reason: AttachError::Slow }) if id == "c3"
    );
    assert!(is_second, "{refused:?}");
    Ok(())
}

#[test]
fn the_longer_path_counts() -> Tried {
    let disk = Disk::new()?;
    let length = |name: &str| disk.text(name).chars().count();
    let mut picture = disk.picture("own/Mu\u{308}ller.png")?;
    let (own, copy) = (
        length("own/Mu\u{308}ller.png"),
        length("copies/a1/copy.png"),
    );
    assert_ne!(own, copy);
    assert!(disk.files.characters(&picture) > own.max(copy));
    assert!(disk.files.characters(&picture) < own + copy);

    picture.copy = picture.copy.map(|copy| AttachmentCopy {
        converted: true,
        ..copy
    });
    assert!(disk.files.characters(&picture) > own + copy);
    let folder = disk.only_the_path(AttachmentKind::Folder, "own");
    assert!(disk.files.characters(&folder) > length("own") + 1);
    Ok(())
}

#[test]
fn a_file_counts_its_line_break_and_its_path_and_nothing_more() -> Tried {
    let disk = Disk::new()?;
    let file = disk.only_the_path(AttachmentKind::File, "own/a.pdf");
    let length = disk.text("own/a.pdf").chars().count();
    assert_eq!(disk.files.characters(&file), 1 + length);
    Ok(())
}

#[test]
fn a_path_counts_as_the_address_that_the_agent_reads() -> Tried {
    let disk = Disk::new()?;
    let file = disk.only_the_path(AttachmentKind::File, "own/x @y.pdf");
    let address = format!("file://{}", disk.text("own/x @y.pdf").replace('@', "%40"));
    assert_eq!(disk.files.characters(&file), 1 + address.chars().count());
    Ok(())
}

#[test]
fn a_folder_counts_the_slash_that_the_agent_gets() -> Tried {
    let disk = Disk::new()?;
    let folder = disk.only_the_path(AttachmentKind::Folder, "own");
    let length = disk.text("own").chars().count();
    assert_eq!(disk.files.characters(&folder), 1 + length + 1);
    Ok(())
}

#[tokio::test]
async fn two_messages_keep_their_order_when_a_disk_does_not_answer() -> Tried {
    static ANSWERS: AtomicBool = AtomicBool::new(false);
    /// Otherwise a failed test would wait for the disk.
    struct Answer;
    impl Drop for Answer {
        fn drop(&mut self) {
            ANSWERS.store(true, Ordering::Relaxed);
        }
    }
    let disk = Disk::new()?;
    let _answer = Answer;
    let files = Files {
        look: |path| {
            let is_slow = path.file_stem().is_some_and(|name| name == "slow");
            while is_slow && !ANSWERS.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(1));
            }
            fs::metadata(path)
        },
        ..disk.files.clone()
    };
    let messages = vec![
        vec![disk.picture("own/slow.png")?],
        vec![disk.only_the_path(AttachmentKind::File, "own/2.pdf")],
    ];
    pause();

    let choosing = tokio::spawn(files.choose(messages));
    // The timer rounds its deadline up, so the choice is still waiting at exactly two seconds.
    for (after, is_over) in [(0, false), (1_900, false), (200, true)] {
        advance(Duration::from_millis(after)).await;
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(1));
            yield_now().await;
        }
        assert_eq!(choosing.is_finished(), is_over, "after {after} ms more");
    }
    let expected = [vec![disk.copy()], vec![Part::File(disk.text("own/2.pdf"))]];
    assert_eq!(choosing.await?, expected);
    Ok(())
}

#[tokio::test]
async fn a_file_in_a_closed_folder_cannot_be_sent() -> Tried {
    let disk = Disk::new()?;
    let files = Files {
        look: |_| Err(ErrorKind::PermissionDenied.into()),
        ..disk.files.clone()
    };
    let notes = disk.only_the_path(AttachmentKind::File, "own/notes.txt");

    let refused = files.are_there(&[notes]).await;

    let is_closed = matches!(
        &refused,
        Err(Unsendable::One {
            reason: AttachError::Access(_),
            ..
        })
    );
    assert!(is_closed, "{refused:?}");
    Ok(())
}
