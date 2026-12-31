use std::fs;

use evomix_host::{AttachmentKind, Source};

use crate::TestResult;
use crate::support::{Computer, png, text};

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
