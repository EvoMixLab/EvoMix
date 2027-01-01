use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Stdio;

use tokio::fs::{File, remove_file};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

use super::format::{BEGINNING, Format};
use super::take::LARGEST;
use super::{AttachError, PATIENCE};

/// Comes with macOS.
pub(super) const SIPS: &str = "/usr/bin/sips";

/// How many pixels a converted picture has at most on its longer side. Agents pass on fewer.
pub(super) const LONGEST_SIDE: usize = 4_096;

/// A picture that no agent takes, and the one that is made of it.
pub(super) struct Foreign {
    pub original: PathBuf,
    pub made: PathBuf,
    /// What `sips` calls the format of the new one.
    pub format: &'static str,
    /// It is larger than any agent needs.
    pub shrinks: bool,
}

/// Makes the new picture, and removes the original.
pub(super) async fn convert(mut sips: Command, foreign: &Foreign) -> Result<(), AttachError> {
    sips.args(["-s", "format", foreign.format]);
    if foreign.shrinks {
        // It would also make a small picture larger.
        sips.arg("-Z").arg(LONGEST_SIDE.to_string());
    }
    let running = sips
        .arg(&foreign.original)
        .arg("--out")
        .arg(&foreign.made)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let mut running = running.map_err(AttachError::Copy)?;
    let Ok(ended) = timeout(PATIENCE, running.wait()).await else {
        // Otherwise it could still write into the folder while that is removed.
        let _ = running.kill().await;
        return Err(AttachError::Damaged);
    };
    if !ended.map_err(AttachError::Copy)?.success() {
        return Err(AttachError::Damaged);
    }
    check(foreign).await?;
    remove_file(&foreign.original)
        .await
        .map_err(AttachError::Copy)
}

/// `sips` also ends without an error when it has written nothing.
async fn check(foreign: &Foreign) -> Result<(), AttachError> {
    let mut made = match File::open(&foreign.made).await {
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(AttachError::Damaged),
        made => made.map_err(AttachError::Copy)?,
    };
    let mut beginning = Vec::new();
    let mut first = (&mut made).take(BEGINNING);
    let read = first.read_to_end(&mut beginning).await;
    read.map_err(AttachError::Copy)?;
    let about = made.metadata().await.map_err(AttachError::Copy)?;
    match Format::of(&beginning) {
        Some(format) if format.converted_to().is_none() => {}
        _ => return Err(AttachError::Damaged),
    }
    if about.len() > LARGEST {
        return Err(AttachError::LargePicture);
    }
    made.sync_all().await.map_err(AttachError::Copy)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use rustix::process::{Pid, test_kill_process};
    use tokio::time::{advance, pause, sleep};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Runs this script as if it were `sips`. In it, `$made` is the path of the new picture.
    async fn converted(script: &str, foreign: &Foreign) -> Result<(), AttachError> {
        let mut shell = Command::new("/bin/sh");
        let last = "for made; do :; done";
        shell.args(["-c", &format!("{last}; {script}"), "sips"]);
        convert(shell, foreign).await
    }

    fn foreign(folder: &tempfile::TempDir) -> std::io::Result<Foreign> {
        let original = folder.path().join("original");
        fs::write(&original, "a HEIC")?;
        Ok(Foreign {
            original,
            made: folder.path().join("photo.jpg"),
            format: "jpeg",
            shrinks: true,
        })
    }

    #[tokio::test]
    async fn sips_gets_what_it_needs() -> TestResult {
        let folder = tempfile::tempdir()?;
        let mut foreign = foreign(&folder)?;
        let script = r#"printf '\377\330\377%s' "$*" > "$made""#;
        let (from, to) = (foreign.original.display(), foreign.made.display());
        let arguments = [
            format!("-s format jpeg -Z 4096 {from} --out {to}"),
            format!("-s format jpeg {from} --out {to}"),
        ];
        for expected in arguments {
            fs::write(&foreign.original, "a HEIC")?;

            converted(script, &foreign).await?;

            let made = fs::read(&foreign.made)?;
            assert_eq!(String::from_utf8_lossy(&made[3..]), expected);
            assert!(!foreign.original.exists(), "nobody needs it any more");
            foreign.shrinks = false;
        }
        Ok(())
    }

    #[tokio::test]
    async fn only_a_new_picture_counts() -> TestResult {
        for (script, code) in [
            // As `sips` does when it finds no picture.
            ("exit 0", "Damaged"),
            ("exit 13", "Damaged"),
            (
                r#"printf '\377\330\377 and more' > "$made"; exit 13"#,
                "Damaged",
            ),
            (r#"echo 'a text' > "$made""#, "Damaged"),
            (
                r#"printf '\377\330\377' > "$made"; dd if=/dev/null of="$made" bs=1 seek=50000001"#,
                "LargePicture",
            ),
        ] {
            let folder = tempfile::tempdir()?;
            let refused = converted(script, &foreign(&folder)?).await;
            assert!(
                format!("{refused:?}").contains(code),
                "{script}: {refused:?}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_program_that_cannot_run_is_no_damaged_picture() -> TestResult {
        let folder = tempfile::tempdir()?;
        let sips = Command::new(folder.path().join("nothing"));

        let refused = convert(sips, &foreign(&folder)?).await;

        assert!(matches!(refused, Err(AttachError::Copy(_))), "{refused:?}");
        Ok(())
    }

    #[tokio::test]
    async fn a_program_that_does_not_end_is_stopped() -> TestResult {
        let folder = tempfile::tempdir()?;
        let foreign = foreign(&folder)?;
        let started = folder.path().join("started");
        let script = format!("echo $$ > '{}'; exec sleep 60", started.display());
        let converting = tokio::spawn(async move { converted(&script, &foreign).await });
        // Ten seconds at most, so that a program that never starts fails the test.
        let mut number = None;
        for _ in 0..1_000 {
            let text = fs::read_to_string(&started).unwrap_or_default();
            if let Ok(found) = text.trim().parse::<i32>() {
                number = Some(found);
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
        let program = Pid::from_raw(number.ok_or("the program did not start")?)
            .ok_or("it has no identifier")?;

        pause();
        advance(PATIENCE + Duration::from_secs(1)).await;
        let refused = converting.await?;

        assert!(matches!(refused, Err(AttachError::Damaged)), "{refused:?}");
        assert!(test_kill_process(program).is_err(), "it still runs");
        Ok(())
    }
}
