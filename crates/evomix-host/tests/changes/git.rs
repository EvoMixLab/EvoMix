use std::env;
use std::path::{Path, PathBuf};

use evomix_host::changes::{Git, GitError};

use crate::TestResult;
use crate::support::{program, with_path};

/// A program that says that it is this version of Git.
fn stand_in(folder: &Path, version: &str) -> TestResult<PathBuf> {
    program(folder, "git", &format!("echo 'git version {version}'"))
}

#[tokio::test]
async fn finds_the_git_of_the_person() -> TestResult {
    let folder = tempfile::tempdir()?;
    let new_enough = [
        "2.40.1",
        "2.32.0",
        "2.39.5 (Apple Git-154)",
        "2.49.0-rc1",
        "2.46.GIT",
        "3.0.0",
    ];
    for version in new_enough {
        let git = stand_in(folder.path(), version)?;
        let folders = [folder.path(), Path::new("/usr/bin"), Path::new("/bin")];

        let found = Git::find(with_path(folders)?).await;

        let found = found.map_err(|error| format!("{version}: {error}"))?;
        assert_eq!(found.path(), git);
    }
    Ok(())
}

#[tokio::test]
async fn says_which_git_is_too_old() -> TestResult {
    let folder = tempfile::tempdir()?;
    let newer = folder.path().join("newer");
    stand_in(&newer, "2.52.0")?;
    for (text, number) in [
        ("2.31.9", "2.31.9"),
        ("2.9.0", "2.9.0"),
        ("1.9.5 (Apple Git-50.3)", "1.9.5"),
    ] {
        let old = stand_in(folder.path(), text)?;
        let folders = with_path([folder.path(), &newer])?;

        let Err(error) = Git::find(folders).await else {
            return Err(format!("{text} is too old").into());
        };

        let message = format!(
            "{} is version {number}, and EvoMix needs 2.32.0 or later",
            old.display()
        );
        assert_eq!(error.to_string(), message);
        let GitError::TooOld { path, found } = error else {
            return Err(format!("{error:?}").into());
        };
        assert_eq!((path, found.to_string()), (old, number.to_owned()));
    }
    Ok(())
}

#[tokio::test]
async fn a_program_that_is_no_git_is_named() -> TestResult {
    let folder = tempfile::tempdir()?;
    for (script, reason) in [
        ("echo hello", r#"it printed "hello""#),
        ("echo 'no license' >&2; exit 1", "no license"),
    ] {
        let path = program(folder.path(), "git", script)?;

        let error = Git::find(with_path([folder.path()])?).await.err();

        let error = error.ok_or("it has no version")?.to_string();
        let path = path.display();
        assert_eq!(error, format!("git --version failed: {path}: {reason}"));
    }
    Ok(())
}

/// The path leads from the folder of this test to a program that is there.
#[tokio::test]
async fn a_relative_folder_in_the_path_does_not_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    stand_in(folder.path(), "2.40.1")?;
    let up = "../".repeat(env::current_dir()?.components().count() - 1);
    let relative = Path::new(&up).join(folder.path().strip_prefix("/")?);
    assert!(relative.join("git").is_file());

    let found = Git::find(with_path([Path::new("."), &relative, Path::new("bin")])?).await;

    assert!(matches!(found, Err(GitError::Missing)), "{found:?}");
    Ok(())
}

/// It opens a dialog that offers to install Git.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_placeholder_of_macos_is_not_started() -> TestResult {
    let folder = tempfile::tempdir()?;
    let later = folder.path().join("later");
    let git = stand_in(&later, "2.40.1")?;
    let link = folder.path().join("link");
    std::os::unix::fs::symlink("/usr/bin", &link)?;
    for nothing_is_installed in ["exit 2", "echo /nowhere/Developer"] {
        program(folder.path(), "xcode-select", nothing_is_installed)?;
        for placeholder in [Path::new("/usr/bin"), &link] {
            let found = Git::find(with_path([folder.path(), placeholder])?).await;
            assert!(matches!(found, Err(GitError::Missing)), "{found:?}");

            let found = Git::find(with_path([folder.path(), placeholder, &later])?).await;
            assert_eq!(found.map_err(|error| error.to_string())?.path(), git);
        }
    }

    program(folder.path(), "xcode-select", "echo /usr/bin")?;
    let folders = [folder.path(), Path::new("/usr/bin"), Path::new("/bin")];
    let found = Git::find(with_path(folders)?).await;

    let found = found.map_err(|error| error.to_string())?;
    assert_eq!(found.path(), "/usr/bin/git");
    Ok(())
}
