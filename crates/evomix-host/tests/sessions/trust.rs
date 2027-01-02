//! No agent starts in a folder before the person has said yes to it.

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use evomix_host::{Host, NewSession, SendError, SessionState, StartError, TrustError};

use crate::TestResult;
use crate::support::{Computer, events_until, in_time, say, send, until};

/// The folder that the host asks about when a session begins in this one, and its repository.
async fn question(
    computer: &Computer,
    host: &Host,
    folder: &Path,
) -> TestResult<(PathBuf, Option<PathBuf>)> {
    let new = NewSession {
        folder: folder.to_owned(),
        ..computer.session("asks", "say hi")
    };
    match host.start(new).await {
        Err(StartError::NotTrusted(asked)) => Ok((asked.folder, asked.repository)),
        other => Err(format!("{}: {other:?}", folder.display()).into()),
    }
}

#[tokio::test]
async fn nothing_starts_before_somebody_has_said_yes() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    let project = computer.project();

    let asked = question(&computer, &host, &project).await?;
    assert_eq!(asked, (project.canonicalize()?, None));
    assert_eq!(host.sessions_after(0).await.sessions, []);
    assert_eq!(computer.starts()?, []);

    host.trust(&asked.0).await?;
    let new = computer.session("s", "say hi");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;

    // Once is enough, also twice and after a restart.
    host.trust(&project).await?;
    host.close().await;
    let host = computer.host().await?;
    let next = computer.session("next", "say hi");
    host.start(next.clone()).await?;
    until(&host, &next.id, SessionState::Finished, true).await
}

#[tokio::test]
async fn a_folder_inside_a_trusted_one_asks_again_and_a_link_to_it_does_not() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let project = computer.project();
    let (inside, link) = (project.join("inside"), computer.folder.join("link"));
    fs::create_dir(&inside)?;
    symlink(&project, &link)?;

    for folder in [&inside, &computer.folder] {
        let asked = question(&computer, &host, folder).await?;
        assert_eq!(asked, (folder.canonicalize()?, None));
    }
    let new = NewSession {
        folder: link,
        ..computer.session("s", "say hi")
    };
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    // Codex gets the folder that was asked about, and not a link that can change.
    assert_eq!(computer.opened()?.len(), 1);
    assert_eq!(computer.starts()?[0].1, project.canonicalize()?);
    Ok(())
}

#[tokio::test]
async fn a_folder_is_stored_with_its_whole_path() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    // From here, which is the folder of this package.
    let folder = Path::new("tests/stand-in");
    host.trust(folder).await?;
    let new = NewSession {
        folder: folder.to_owned(),
        ..computer.session("s", "say hi")
    };

    host.start(new).await?;

    let stored = &host.sessions_after(0).await.sessions[0].folder;
    assert_eq!(Path::new(stored), std::env::current_dir()?.join(folder));
    Ok(())
}

#[tokio::test]
async fn a_session_whose_folder_leads_elsewhere_asks_again() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let (other, link) = (computer.folder.join("other"), computer.folder.join("link"));
    fs::create_dir(&other)?;
    symlink(computer.project(), &link)?;
    let new = NewSession {
        folder: link.clone(),
        ..computer.session("s", "say hi")
    };
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    host.stop(&new.id).await;
    let events = events_until(&host, &new.id, SessionState::Finished, false).await?;
    fs::remove_file(&link)?;
    symlink(&other, &link)?;

    let result = send(&host, &new.id, "2", "say ho").await?;

    let Err(SendError::NotTrusted(asked)) = result else {
        return Err(format!("{result:?}").into());
    };
    let folder = asked.folder;
    assert_eq!((&folder, asked.repository), (&other.canonicalize()?, None));
    let after = events_until(&host, &new.id, SessionState::Finished, false).await?;
    assert_eq!(after, events);
    host.trust(&folder).await?;
    say(&host, &new.id, "say ho").await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(computer.starts()?[1].1, folder);
    Ok(())
}

fn git(folder: &Path, arguments: &[&str]) -> TestResult {
    // Nothing of the person who runs this test, such as a hook or a key for signing.
    let mut command = Command::new("git");
    command.env("GIT_CONFIG_GLOBAL", "/dev/null");
    command.env("GIT_CONFIG_NOSYSTEM", "1");
    for setting in [
        "user.name=a",
        "user.email=a@example.com",
        "protocol.file.allow=always",
    ] {
        command.args(["-c", setting]);
    }
    let output = command.arg("-C").arg(folder).args(arguments).output()?;
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {errors}");
    Ok(())
}

#[tokio::test]
async fn the_question_names_the_repository() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    let place = computer.folder.canonicalize()?;
    let main = place.join("main");
    for repository in ["library", "main"] {
        let folder = place.join(repository);
        fs::create_dir_all(folder.join("src"))?;
        fs::write(folder.join("src/file"), "")?;
        git(&folder, &["init", "--quiet"])?;
        git(&folder, &["add", "."])?;
        git(&folder, &["commit", "--quiet", "--message", "begin"])?;
    }
    git(&main, &["submodule", "--quiet", "add", "../library"])?;
    for worktree in ["../linked", "../before", "../endless"] {
        git(&main, &["worktree", "add", "--quiet", worktree])?;
    }
    fs::rename(place.join("before"), place.join("moved"))?;
    git(&place, &["clone", "--quiet", "--bare", "main", "bare.git"])?;
    git(
        &place.join("bare.git"),
        &["worktree", "add", "--quiet", "../only", "-b", "only"],
    )?;
    // Anybody can write into a folder that it belongs to a repository of somebody else.
    for folder in ["copied", "invented"] {
        fs::create_dir_all(place.join(folder).join("src"))?;
    }
    fs::copy(place.join("linked/.git"), place.join("copied/.git"))?;
    let link = fs::read_to_string(place.join("endless/.git"))?;
    let padding = " ".repeat(9_000);
    fs::write(place.join("endless/.git"), link.replacen(' ', &padding, 1))?;
    let entry = place.join("invented/entry");
    fs::create_dir(&entry)?;
    fs::write(place.join("invented/.git"), "gitdir: entry")?;
    fs::write(entry.join("gitdir"), "../.git")?;
    fs::write(entry.join("commondir"), "../../main/.git")?;

    for (folder, repository) in [
        ("main", None),
        ("main/src", Some("main")),
        ("linked", Some("main")),
        ("linked/src", Some("main")),
        ("moved", None),
        ("moved/src", Some("moved")),
        ("main/library", None),
        ("main/library/src", Some("main/library")),
        ("only", None),
        ("only/src", Some("only")),
        ("copied", None),
        ("copied/src", Some("copied")),
        ("invented", None),
        ("invented/src", Some("invented")),
        ("endless", None),
        ("endless/src", Some("endless")),
        ("web-shop", None),
    ] {
        let folder = place.join(folder);
        let asked = question(&computer, &host, &folder).await?;
        assert_eq!(asked, (folder, repository.map(|root| place.join(root))));
    }
    git(&main, &["worktree", "repair", "../moved"])?;
    let moved = place.join("moved");
    assert_eq!(
        question(&computer, &host, &moved).await?,
        (moved, Some(main))
    );
    Ok(())
}

#[tokio::test]
async fn a_pipe_in_the_place_of_a_repository_keeps_nobody_waiting() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    let project = computer.project().canonicalize()?;
    let pipe = project.join(".git");
    assert!(Command::new("mkfifo").arg(&pipe).status()?.success());

    let asked = in_time(question(&computer, &host, &project)).await;

    // If somebody waits at the pipe after all, this lets them go.
    drop(File::options().read(true).write(true).open(&pipe)?);
    assert_eq!(asked??, (project, None));
    in_time(host.close()).await
}

#[tokio::test]
async fn a_folder_that_cannot_be_opened_is_refused() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    for (folder, expected) in [
        ("/no/such/folder", "No such file or directory (os error 2)"),
        ("/bin/sh", "Not a directory (os error 20)"),
    ] {
        let new = NewSession {
            folder: folder.into(),
            ..computer.session("s", "say hi")
        };

        let Err(StartError::Folder { path, reason }) = host.start(new).await else {
            return Err(format!("started in {folder}").into());
        };
        assert_eq!(
            (path.to_str(), reason.to_string()),
            (Some(folder), expected.to_owned())
        );
        let Err(TrustError::Folder { path, reason }) = host.trust(Path::new(folder)).await else {
            return Err(format!("trusts {folder}").into());
        };
        assert_eq!(
            (path.to_str(), reason.to_string()),
            (Some(folder), expected.to_owned())
        );
    }
    assert_eq!(host.sessions_after(0).await.sessions, []);
    Ok(())
}
