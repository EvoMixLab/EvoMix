#[cfg(target_os = "macos")]
use std::{fs, path::Path, process::Command};

use evomix_host::{AttachmentKind, Source};

use crate::TestResult;
use crate::support::Computer;

/// Two pictures of 300 × 200 pixels.
const HEIC: &[u8] = include_bytes!("pictures/small.heic");
const AVIF: &[u8] = include_bytes!("pictures/small.avif");

/// A TIFF of this size.
#[cfg(target_os = "macos")]
fn tiff(computer: &Computer, width: u32, height: u32) -> TestResult<std::path::PathBuf> {
    let source = computer.file("source.heic", HEIC)?;
    let made = computer.path(format!("{width} x {height}.tiff"));
    let status = Command::new("/usr/bin/sips")
        .args(["-s", "format", "tiff", "-z"])
        .args([height.to_string(), width.to_string()])
        .arg(source)
        .arg("--out")
        .arg(&made)
        .stdout(std::process::Stdio::null())
        .status()?;
    assert!(status.success());
    Ok(made)
}

#[cfg(target_os = "macos")]
fn size(picture: &Path) -> TestResult<(usize, usize)> {
    let size = imagesize::size(picture)?;
    Ok((size.width, size.height))
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_picture_that_no_agent_takes_is_converted() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let scan = tiff(&computer, 300, 200)?;
    let jpeg = b"\xff\xd8\xff".as_slice();
    let png = b"\x89PNG".as_slice();
    for (path, name, beginning) in [
        (computer.file("IMG_0815.HEIC", HEIC)?, "IMG_0815.jpg", jpeg),
        (computer.file("photo.avif", AVIF)?, "photo.png", png),
        (scan, "300 x 200.png", png),
    ] {
        let original = fs::read(&path)?;
        let bytes = original.clone();
        let data = path.file_name().ok_or("it has no name")?;
        let data = data.to_string_lossy().into_owned();
        for source in [
            Source::Path(path.clone()),
            Source::Data { name: data, bytes },
        ] {
            let attachment = host.attach(source).await?;

            let copy = computer.copy(&attachment)?;
            assert_eq!(copy.file_name(), Some(name.as_ref()));
            assert!(fs::read(&copy)?.starts_with(beginning), "{name}");
            assert_eq!(size(&copy)?, (300, 200), "{name}");
            let folder = copy.parent().ok_or("it has no folder")?;
            assert_eq!(fs::read_dir(folder)?.count(), 1, "the first copy is gone");
            assert_eq!(attachment.kind, AttachmentKind::Picture);
            assert_eq!(attachment.size, Some(u64::try_from(original.len())?));
            assert!(attachment.copy.is_some_and(|copy| copy.converted));
        }
        assert_eq!(fs::read(&path)?, original, "it belongs to the person");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_large_one_becomes_smaller() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    for (width, height, expected) in [
        (5_000, 100, (4_096, 82)),
        (100, 5_000, (82, 4_096)),
        (4_096, 100, (4_096, 100)),
        (100, 100, (100, 100)),
    ] {
        let path = tiff(&computer, width, height)?;

        let attachment = host.attach(Source::Path(path)).await?;

        assert_eq!(size(&computer.copy(&attachment)?)?, expected);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_damaged_one_is_refused() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    let path = computer.file("photo.heic", &HEIC[..HEIC.len() / 2])?;

    let refused = host.attach(Source::Path(path)).await;

    let is_damaged = matches!(refused, Err(evomix_host::AttachError::Damaged));
    assert!(is_damaged, "{refused:?}");
    assert!(computer.kept()?.is_empty());
    assert!(computer.records().await?.is_empty());
    Ok(())
}

/// Nothing there could convert it.
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn a_foreign_picture_is_a_file() -> TestResult {
    let computer = Computer::new()?;
    let host = computer.host().await?;
    for (name, bytes) in [("photo.heic", HEIC), ("photo.avif", AVIF)] {
        let path = computer.file(name, bytes)?;
        let attachment = host.attach(Source::Path(path)).await?;
        assert_eq!(attachment.kind, AttachmentKind::File);
        assert_eq!(attachment.copy, None);

        let data = Source::Data {
            name: name.to_owned(),
            bytes: bytes.to_vec(),
        };
        let attachment = host.attach(data).await?;
        assert_eq!(attachment.kind, AttachmentKind::File);
        assert_eq!(std::fs::read(computer.copy(&attachment)?)?, bytes);
        assert_eq!(attachment.copy.map(|copy| copy.file), Some(name.to_owned()));
    }
    Ok(())
}
