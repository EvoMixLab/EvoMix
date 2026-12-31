use std::fs::{self, File, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::Command;

use evomix_host::{AttachError, Host, Source};

use crate::TestResult;
use crate::support::{Computer, png};

/// The name of the reason why this is refused, without any detail.
async fn refusal(host: &Host, source: Source) -> TestResult<String> {
    match host.attach(source).await {
        Ok(attachment) => Err(format!("it was added: {attachment:?}").into()),
        Err(error) => {
            let code = format!("{error:?}");
            Ok(code.split('(').next().unwrap_or_default().to_owned())
        }
    }
}

#[tokio::test]
async fn nothing_is_left_of_what_is_refused() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let _socket = UnixListener::bind(computer.path("socket"))?;
    let made = Command::new("mkfifo").arg(computer.path("pipe")).status()?;
    assert!(made.success());
    let folder = computer.path("a\nfolder");
    fs::create_dir(&folder)?;
    let large = computer.file("large.png", &png(3, 2))?;
    File::options()
        .write(true)
        .open(&large)?
        .set_len(50_000_001)?;
    for (path, code) in [
        (computer.path("nothing.png"), "Missing"),
        (computer.file("a.txt", b"a text")?.join("b.txt"), "Missing"),
        (computer.path("pipe"), "Kind"),
        (computer.path("socket"), "Kind"),
        (PathBuf::from("/dev/null"), "Kind"),
        (PathBuf::from("/"), "Kind"),
        (large, "LargePicture"),
        (
            computer.file("wide.png", &png(50_000, 50_000))?,
            "LargePicture",
        ),
        (computer.file("cut.png", &png(3, 2)[..20])?, "Damaged"),
        (computer.file("line\nbreak.pdf", b"%PDF-1.7")?, "Name"),
        (computer.file("escape\u{1b}[31m.txt", b"a text")?, "Name"),
        (computer.file("tab\t.txt", b"a text")?, "Name"),
        (folder, "Name"),
    ] {
        let case = format!("{path:?}");
        assert_eq!(refusal(&host, Source::Path(path)).await?, code, "{case}");
        assert!(computer.kept()?.is_empty(), "{case}");
    }

    let mut picture = png(3, 2);
    picture.resize(50_000_001, 0);
    for (bytes, code) in [
        (picture, "LargePicture"),
        (vec![b'a'; 50_000_001], "LargeData"),
        (png(12_000, 10_001), "LargePicture"),
        (png(3, 0), "Damaged"),
    ] {
        let name = "data".to_owned();
        assert_eq!(refusal(&host, Source::Data { name, bytes }).await?, code);
        assert!(computer.kept()?.is_empty(), "{code}");
    }

    assert!(computer.records().await?.is_empty());
    Ok(())
}

/// APFS has only names that are valid UTF-8.
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn a_name_that_is_not_utf_8_is_only_for_pictures() -> TestResult {
    use std::os::unix::ffi::OsStrExt;

    let computer = Computer::new()?;
    let host = computer.host().await?;
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9.png");
    let path = computer.file(name, b"a text")?;
    assert_eq!(refusal(&host, Source::Path(path)).await?, "Name");

    let path = computer.file(name, &png(3, 2))?;
    let attachment = host.attach(Source::Path(path)).await?;

    assert_eq!(attachment.name, "caf\u{fffd}.png");
    assert_eq!(attachment.path, None);
    assert_eq!(
        attachment.copy.map(|copy| copy.file),
        Some("caf_.png".to_owned())
    );
    Ok(())
}

#[tokio::test]
async fn what_cannot_be_read_is_refused_with_the_reason() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let file = computer.file("secret.txt", b"a text")?;
    let folder = computer.path("secrets");
    fs::create_dir(&folder)?;
    for path in [file, folder] {
        fs::set_permissions(&path, Permissions::from_mode(0o000))?;
        if File::open(&path).is_ok() {
            eprintln!("skipped, because this account may read everything");
            return Ok(());
        }

        let refused = host.attach(Source::Path(path)).await;

        let Err(AttachError::Access(reason)) = refused else {
            return Err(format!("{refused:?}").into());
        };
        assert_eq!(reason.kind(), ErrorKind::PermissionDenied);
    }
    Ok(())
}

/// What people have written matters more than the copies of their pictures.
#[tokio::test]
async fn a_host_that_cannot_keep_copies_opens_all_the_same() -> TestResult {
    for (in_the_way, can_be_listed) in [
        ("a file", false),
        ("a link to nothing", true),
        ("a folder that nobody may read", false),
        ("a folder that nobody may change", true),
    ] {
        let computer = Computer::new()?;
        let folder = computer.attachments();
        let close = |mode| {
            fs::create_dir(&folder)?;
            fs::set_permissions(&folder, Permissions::from_mode(mode))
        };
        match in_the_way {
            "a file" => fs::write(&folder, "")?,
            "a link to nothing" => symlink(computer.path("nothing"), &folder)?,
            "a folder that nobody may read" => close(0o000)?,
            _ => close(0o500)?,
        }
        if fs::write(folder.join("test"), "").is_ok() {
            eprintln!("skipped, because this account may write everywhere");
            return Ok(());
        }

        let host = computer.host().await?;
        let notes = computer.file("notes.md", b"# Notes")?;
        let added = host.attach(Source::Path(notes)).await?;
        let picture = computer.file("login.png", &png(3, 2))?;
        let refused = host.attach(Source::Path(picture)).await;
        let kept = host.keep_attachments(&[]).await;

        if folder.is_dir() {
            // Otherwise it would stay behind.
            fs::set_permissions(&folder, Permissions::from_mode(0o700))?;
        }
        let Err(AttachError::Copy(reason)) = refused else {
            return Err(format!("{in_the_way}: {refused:?}").into());
        };
        let has_a_path = reason.to_string().contains("attachments");
        assert!(!has_a_path, "it can go into a log: {reason}");
        assert_eq!(kept.is_ok(), can_be_listed, "{in_the_way}: {kept:?}");
        assert_eq!(computer.records().await?, [added.id].into());
    }
    Ok(())
}

#[tokio::test]
async fn a_copy_goes_away_if_its_record_cannot_be_written() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    computer.sql("DROP TABLE attachment".to_owned()).await?;
    let picture = computer.file("login.png", &png(3, 2))?;

    assert_eq!(refusal(&host, Source::Path(picture)).await?, "Store");

    assert!(computer.kept()?.is_empty());
    Ok(())
}
