use std::ffi::OsStr;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs};

use evomix_host::changes::{Git, GitError};
use tokio::time::{resume, sleep};

use crate::TestResult;
#[cfg(target_os = "macos")]
use crate::support::Lab;
use crate::support::{program, with_path};

/// Where an agent works, if that does not matter. None of the programs is there.
const SESSION: &str = "/var/empty";

/// A program that says that it is this version of Git.
fn stand_in(folder: &Path, version: &str) -> TestResult<PathBuf> {
    program(folder, "git", &format!("echo 'git version {version}'"))
}

/// Finds it for somebody with these folders in their `PATH`.
async fn find<Folder: AsRef<OsStr>>(
    folders: impl IntoIterator<Item = Folder>,
    session: impl AsRef<Path>,
) -> TestResult<Result<Git, GitError>> {
    Ok(Git::find(with_path(folders)?, session.as_ref()).await)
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

        let found = find(folders, SESSION).await?;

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

        let Err(error) = find([folder.path(), &newer], SESSION).await? else {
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

        let error = find([folder.path()], SESSION).await?.err();

        let error = error.ok_or("it has no version")?.to_string();
        let path = path.display();
        assert_eq!(error, format!("git --version failed: {path}: {reason}"));
    }
    Ok(())
}

/// At its first start, the `git` of macOS looks for the developer tools.
#[tokio::test(start_paused = true)]
async fn the_first_start_may_take_twenty_seconds() -> TestResult {
    let folder = tempfile::tempdir()?;
    let looked = folder.path().join("looked");
    let waits = format!("until [ -e '{}' ]; do sleep 0.01; done", looked.display());
    let script = format!("{waits}; echo 'git version 2.40.1'");
    let git = program(folder.path(), "git", &script)?;
    let looks = async {
        sleep(Duration::from_secs(20)).await;
        // Until now, the clock went on at once whenever everybody waited.
        resume();
        fs::write(&looked, "")
    };

    let found = find([folder.path(), Path::new("/bin")], SESSION);
    let (found, written) = tokio::join!(found, looks);

    written?;
    assert_eq!(found??.path(), git);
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

    let found = find([Path::new("."), &relative, Path::new("bin")], SESSION).await?;

    assert!(matches!(found, Err(GitError::Missing)), "{found:?}");
    Ok(())
}

/// An agent could have written it, and could let a link lead somewhere else.
#[tokio::test]
async fn a_git_from_the_folder_of_the_session_does_not_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    let session = folder.path().join("shop");
    let (tools, links) = (session.join("tools/bin"), folder.path().join("links"));
    let inner = stand_in(&tools, "2.40.1")?;
    fs::create_dir(&links)?;
    symlink(&inner, links.join("git"))?;
    let other = folder.path().join("shop and more");
    let outer = stand_in(&other, "2.41.0")?;

    let found = find([&tools, &links, &other], &session).await??;
    assert_eq!(found.path(), outer);
    let (outward, through) = (session.join("outward"), folder.path().join("through"));
    fs::create_dir(&outward)?;
    symlink(&outer, outward.join("git"))?;
    symlink(&other, session.join("bin"))?;
    symlink(outward.join("git"), links.join("git 2"))?;
    fs::create_dir(&through)?;
    symlink("../links/git 2", through.join("git"))?;
    let inside = [&tools, &links, &outward, &session.join("bin"), &through];
    let found = find(inside.into_iter().chain([&other]), &session).await??;
    assert_eq!(found.path(), outer);
    let error = find(inside, &session)
        .await?
        .err()
        .ok_or("all are inside")?;
    let words = "git is not installed, not in the PATH, or only in the folder of the session";
    assert_eq!(error.to_string(), words);
    let found = find([&tools, &links, &other], &other).await??;
    assert_eq!(found.path(), inner);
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
            let found = find([folder.path(), placeholder], SESSION).await?;
            assert!(matches!(found, Err(GitError::Missing)), "{found:?}");

            let found = find([folder.path(), placeholder, &later], SESSION).await?;
            assert_eq!(found?.path(), git);
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_git_of_macos_counts_with_its_tools() -> TestResult {
    let folder = tempfile::tempdir()?;
    let folders = [Path::new(SESSION), folder.path(), Path::new("/usr/bin")];
    // It gets no variables, because some of them would change its answer.
    let answers = r#"[ -n "$HOME" ] || echo /usr/bin"#;
    let select = program(folder.path(), "xcode-select", answers)?;
    assert_eq!(find(folders, SESSION).await??.path(), "/usr/bin/git");

    // An agent could have written this one. That of the system knows the tools that built this test.
    program(folder.path(), "xcode-select", "exit 2")?;
    let found = find(folders, folder.path()).await??;
    assert_eq!(found.path(), "/usr/bin/git");

    // Nobody knows whether Git is there if this program does not start.
    Lab::shell(folder.path(), "echo '#!/nowhere' > xcode-select")?;
    let error = find(folders, SESSION).await?.err().ok_or("no answer")?;
    let words = "No such file or directory (os error 2)";
    let words = format!("git --version failed: {}: {words}", select.display());
    assert_eq!(error.to_string(), words);
    Ok(())
}
