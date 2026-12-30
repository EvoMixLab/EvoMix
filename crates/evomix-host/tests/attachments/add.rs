use std::collections::BTreeSet;
use std::fs::{self, File, Permissions};
use std::future::{Future, poll_fn};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::pin::pin;
use std::task::Poll;
use std::time::{Duration, UNIX_EPOCH};

use evomix_host::{Attachment, AttachmentCopy, AttachmentKind, Source};
use tokio::task::yield_now;
use tokio::time::{sleep, timeout};

use crate::TestResult;
use crate::support::{Computer, mode, png, text};

/// The beginning of a picture of each kind that agents take. Nothing reads more of it.
fn pictures() -> [(&'static str, Vec<u8>); 4] {
    let jpeg = b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\
                 \xff\xc0\0\x11\x08\0\x02\0\x03\x03\x01\x22\0\x02\x11\x01\x03\x11\x01";
    let gif = b"GIF89a\x03\0\x02\0\0\0\0";
    let webp = b"RIFF\x1a\0\0\0WEBPVP8L\x0e\0\0\0\x2f\x02\x40\0\0";
    [
        ("login.png", png(3, 2)),
        ("photo.jpg", jpeg.to_vec()),
        ("moving.gif", gif.to_vec()),
        ("logo.webp", webp.to_vec()),
    ]
}

#[tokio::test]
async fn a_picture_is_copied_byte_by_byte() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let mut added = BTreeSet::new();
    for (name, picture) in pictures() {
        let path = computer.file(name, &picture)?;
        let changed = UNIX_EPOCH + Duration::new(1_798_624_801, 123_456_000);
        File::options()
            .write(true)
            .open(&path)?
            .set_modified(changed)?;

        let attachment = host.attach(Source::Path(path.clone())).await?;

        let copy = computer.copy(&attachment)?;
        assert_eq!(fs::read(&copy)?, picture);
        assert_eq!(mode(&copy)?, mode(&path)?);
        let expected = Attachment {
            id: attachment.id.clone(),
            kind: AttachmentKind::Picture,
            name: name.to_owned(),
            path: text(&path),
            size: Some(u64::try_from(picture.len())?),
            modified: Some(1_798_624_801_123_456_000),
            copy: Some(AttachmentCopy {
                file: name.to_owned(),
                converted: false,
            }),
        };
        assert_eq!(attachment, expected);
        added.insert(attachment.id);
    }

    assert_eq!(mode(&computer.attachments())?, 0o700);
    assert_eq!(computer.kept()?, added);
    assert_eq!(computer.records().await?, added);
    Ok(())
}

#[tokio::test]
async fn a_file_and_a_folder_keep_only_their_path() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    let folder = computer.path("design");
    fs::create_dir(&folder)?;
    for (path, kind, size) in [
        (
            computer.file("notes.md", b"# Notes")?,
            AttachmentKind::File,
            Some(7),
        ),
        (
            computer.file("logo.svg", svg)?,
            AttachmentKind::File,
            Some(41),
        ),
        (
            computer.file("empty.png", b"")?,
            AttachmentKind::File,
            Some(0),
        ),
        (folder, AttachmentKind::Folder, None),
    ] {
        let attachment = host.attach(Source::Path(path.clone())).await?;

        assert_eq!((attachment.kind, attachment.size), (kind, size), "{path:?}");
        assert_eq!(attachment.path, text(&path));
        assert_eq!(attachment.modified.is_some(), kind == AttachmentKind::File);
        assert_eq!(attachment.copy, None);
    }

    assert!(computer.kept()?.is_empty());
    assert_eq!(computer.records().await?.len(), 4);
    Ok(())
}

#[tokio::test]
async fn data_is_kept_whatever_it_is() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    for (name, bytes, kind, file) in [
        (
            "Pasted picture",
            png(3, 2),
            AttachmentKind::Picture,
            "Pasted picture.png",
        ),
        (
            "invoice.pdf",
            b"%PDF-1.7".to_vec(),
            AttachmentKind::File,
            "invoice.pdf",
        ),
        ("nothing", Vec::new(), AttachmentKind::File, "nothing"),
    ] {
        let data = Source::Data {
            name: name.to_owned(),
            bytes: bytes.clone(),
        };
        let attachment = host.attach(data).await?;

        assert_eq!(fs::read(computer.copy(&attachment)?)?, bytes);
        let expected = Attachment {
            id: attachment.id.clone(),
            kind,
            name: name.to_owned(),
            path: None,
            size: Some(u64::try_from(bytes.len())?),
            modified: None,
            copy: Some(AttachmentCopy {
                file: file.to_owned(),
                converted: false,
            }),
        };
        assert_eq!(attachment, expected);
    }
    Ok(())
}

#[tokio::test]
async fn a_link_leads_to_the_real_file() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    fs::create_dir(computer.path("elsewhere"))?;
    let real = computer.file("elsewhere/real.png", &png(3, 2))?;
    let link = computer.path("link.png");
    symlink(&real, &link)?;

    let attachment = host.attach(Source::Path(link)).await?;

    assert_eq!(attachment.name, "real.png");
    assert_eq!(attachment.path, text(&real));
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_locked_picture_can_be_added() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let path = computer.file("locked.png", &png(3, 2))?;
    let lock = |flag: &str| {
        let mut command = std::process::Command::new("/usr/bin/chflags");
        command.arg(flag).arg(&path).status()
    };
    assert!(lock("uchg")?.success());
    let attachment = host.attach(Source::Path(path.clone())).await;
    // Otherwise the folder of this test could not be removed.
    assert!(lock("nouchg")?.success());

    fs::remove_file(computer.copy(&attachment?)?)?;
    Ok(())
}

#[tokio::test]
async fn a_picture_that_only_its_owner_reads_gets_an_ordinary_copy() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let path = computer.file("private.png", &png(3, 2))?;
    let ordinary = mode(&path)?;
    fs::set_permissions(&path, Permissions::from_mode(0o400))?;

    let attachment = host.attach(Source::Path(path)).await?;

    assert_eq!(mode(&computer.copy(&attachment)?)?, ordinary);
    Ok(())
}

#[tokio::test]
async fn unusual_names_arrive() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    for name in [
        "\u{7167}\u{7247}.png",
        "نمی\u{200c}خواهم.png",
        "👨\u{200d}👩\u{200d}👧.png",
        "exe\u{202e}gpj.png",
        "soft\u{ad}hyphen.png",
        "zero\u{200b}width.png",
        "line\u{2028}.png",
        "recording\u{202f}1.png",
        "blank.png ",
        "back\\slash @2x.png",
    ] {
        for content in [png(3, 2).as_slice(), b"a text"] {
            let path = computer.file(name, content)?;

            let attachment = host.attach(Source::Path(path.clone())).await?;

            assert_eq!(attachment.path, text(&path));
            if attachment.kind == AttachmentKind::Picture {
                let copy = computer.copy(&attachment)?;
                assert_eq!(fs::read(&copy)?, content);
                let name = attachment.copy.ok_or("there is no copy")?.file;
                let harmless = |sign: char| sign.is_alphanumeric() || " ._".contains(sign);
                assert!(name.chars().all(harmless), "{name:?}");
                assert!(name.ends_with(".png"), "{name:?}");
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn the_name_of_data_does_not_lead_out_of_its_folder() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    for name in ["../../x", "/etc/hosts", ".hidden", "..", ""] {
        let data = Source::Data {
            name: name.to_owned(),
            bytes: b"a text".to_vec(),
        };
        let attachment = host.attach(data).await?;

        let folder = computer.attachments().join(&attachment.id);
        let inside: Vec<_> = fs::read_dir(folder)?.collect::<Result<_, _>>()?;
        assert_eq!(inside.len(), 1, "{name:?}");
        assert_eq!(inside[0].path(), computer.copy(&attachment)?);
        assert!(!inside[0].file_name().to_string_lossy().starts_with('.'));
    }
    assert_eq!(computer.kept()?, computer.records().await?);
    Ok(())
}

#[tokio::test]
async fn a_picture_with_a_line_break_in_its_name_is_added() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let path = computer.file("a\nb.png", &png(3, 2))?;

    let attachment = host.attach(Source::Path(path)).await?;

    assert_eq!(
        (attachment.name.as_str(), &attachment.path),
        ("ab.png", &None)
    );
    let copy = attachment.copy.ok_or("there is no copy")?;
    assert_eq!(copy.file, "a_b.png");
    Ok(())
}

#[tokio::test]
async fn a_caller_that_stops_waiting_leaves_nothing_half_done() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let path = computer.file("login.png", &png(3, 2))?;
    for turns in (0..6).cycle().take(50) {
        let mut adding = pin!(host.attach(Source::Path(path.clone())));
        let _ = poll_fn(|context| Poll::Ready(adding.as_mut().poll(context))).await;
        for _ in 0..turns {
            yield_now().await;
        }
    }

    let stored = async {
        while computer.records().await?.len() < 50 {
            sleep(Duration::from_millis(10)).await;
        }
        TestResult::Ok(())
    };
    timeout(Duration::from_secs(30), stored).await??;
    assert_eq!(computer.kept()?, computer.records().await?);
    Ok(())
}

#[tokio::test]
async fn copies_are_next_to_the_real_database() -> TestResult {
    let computer = Computer::new()?;
    computer.host().await?.close().await;
    let link = computer.path("sessions.db");
    symlink(computer.database(), &link)?;
    let host = evomix_host::Host::open(&link, "/bin/sh".as_ref()).await?;
    let path = computer.file("login.png", &png(3, 2))?;

    let attachment = host.attach(Source::Path(path)).await?;

    assert_eq!(computer.kept()?, [attachment.id].into());
    Ok(())
}
