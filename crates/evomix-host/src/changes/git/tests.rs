use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use rustix::process::{Pid, test_kill_process};
use tempfile::TempDir;
use tokio::time::{pause, sleep, timeout};

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A `git` that does this for every command, and the folder in which it is.
fn stand_in(script: &str) -> io::Result<(TempDir, Git)> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("git");
    fs::write(&path, format!("#!/bin/sh\n{script}\n"))?;
    fs::set_permissions(&path, Permissions::from_mode(0o755))?;
    let environment = [
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/home/person"),
        ("XDG_CONFIG_HOME", "/home/person/settings"),
        ("GIT_CONFIG_GLOBAL", "/home/person/git"),
        ("GIT_CONFIG_SYSTEM", "/home/all/git"),
        ("GIT_DIR", "/another"),
        ("GIT_INDEX_FILE", "/another/index"),
        ("GIT_EXTERNAL_DIFF", "program"),
        ("GIT_CONFIG_PARAMETERS", "'core.fsmonitor=program'"),
        ("LANG", "de_DE.UTF-8"),
    ];
    let git = Git {
        path,
        version: LOWEST,
        environment: environment.into_iter().collect(),
    };
    Ok((folder, git))
}

/// The variables that the program gets, without those that the shell adds.
async fn variables(command: Command) -> Result<BTreeSet<String>, GitError> {
    let printed = run("env", command, Vec::new()).await?.output;
    let text = String::from_utf8_lossy(&printed).into_owned();
    let added = |line: &&str| {
        !["PWD=", "SHLVL=", "_="]
            .iter()
            .any(|name| line.starts_with(name))
    };
    Ok(text.lines().filter(added).map(ToOwned::to_owned).collect())
}

fn expected(lines: &[&str]) -> BTreeSet<String> {
    lines.iter().map(|line| (*line).to_owned()).collect()
}

#[tokio::test]
async fn nothing_of_the_person_reaches_a_command() -> TestResult {
    let (folder, git) = stand_in("exec /usr/bin/env")?;

    assert_eq!(
        variables(git.command(folder.path(), None)).await?,
        expected(&[
            "PATH=/usr/bin:/bin",
            "HOME=/var/empty",
            "LC_ALL=C",
            "GIT_CONFIG_NOSYSTEM=1",
            "GIT_CONFIG_GLOBAL=/dev/null",
            "GIT_ATTR_NOSYSTEM=1",
            "GIT_NO_LAZY_FETCH=1",
            "GIT_ALLOW_PROTOCOL=",
            "GIT_TERMINAL_PROMPT=0",
            "GIT_OPTIONAL_LOCKS=0",
            "GIT_LITERAL_PATHSPECS=1",
        ])
    );
    Ok(())
}

#[tokio::test]
async fn only_the_places_of_the_settings_reach_reading() -> TestResult {
    let (folder, git) = stand_in("exec /usr/bin/env")?;

    assert_eq!(
        variables(git.reading(Some(folder.path()))).await?,
        expected(&[
            "PATH=/usr/bin:/bin",
            "HOME=/home/person",
            "XDG_CONFIG_HOME=/home/person/settings",
            "GIT_CONFIG_GLOBAL=/home/person/git",
            "GIT_CONFIG_SYSTEM=/home/all/git",
            "LC_ALL=C",
            "GIT_NO_LAZY_FETCH=1",
            "GIT_ALLOW_PROTOCOL=",
            "GIT_TERMINAL_PROMPT=0",
            "GIT_OPTIONAL_LOCKS=0",
        ])
    );
    Ok(())
}

#[tokio::test]
async fn an_error_has_the_words_of_git() -> TestResult {
    let (folder, git) = stand_in("echo 'error: one' >&2; echo 'fatal: two' >&2; exit 128")?;
    let error = run("status", git.command(folder.path(), None), Vec::new()).await;
    let message = "git status failed: error: one\nfatal: two";
    assert_eq!(error.err().ok_or("it failed")?.to_string(), message);

    let (folder, git) = stand_in("exit 3")?;
    let error = run("status", git.command(folder.path(), None), Vec::new()).await;
    let message = "git status failed: exit status: 3";
    assert_eq!(error.err().ok_or("it failed")?.to_string(), message);

    let (folder, git) = stand_in("seq 100000 >&2; exit 1")?;
    let error = run("status", git.command(folder.path(), None), Vec::new()).await;
    let Err(GitError::Failed { reason, .. }) = error else {
        return Err("it failed".into());
    };
    assert!(reason.len() <= 4096 && reason.ends_with("99999\n100000"));
    Ok(())
}

#[tokio::test]
async fn a_long_input_and_a_long_output_do_not_wait_for_each_other() -> TestResult {
    let (folder, git) = stand_in("exec cat")?;
    let input: Vec<u8> = (0_u32..1_000_000).flat_map(u32::to_le_bytes).collect();

    let ended = run("cat", git.command(folder.path(), None), input.clone()).await?;

    assert!(ended.output == input);
    Ok(())
}

#[tokio::test]
async fn it_goes_with_everything_that_it_started() -> TestResult {
    let (folder, git) =
        stand_in("sleep 1000 & echo $$ $! > started.new; mv started.new started; wait")?;
    let list = folder.path().join("started");
    let mut command = git.command(folder.path(), None);
    command.current_dir(folder.path());
    let running = tokio::spawn(run("status", command, Vec::new()));
    while !list.exists() {
        sleep(Duration::from_millis(10)).await;
    }
    let started = fs::read_to_string(&list)?;
    let numbers: Vec<i32> = started
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    assert_eq!(numbers.len(), 2);

    running.abort();

    let gone = async {
        for number in numbers.into_iter().filter_map(Pid::from_raw) {
            while test_kill_process(number).is_ok() {
                sleep(Duration::from_millis(10)).await;
            }
        }
    };
    timeout(Duration::from_secs(10), gone).await?;
    Ok(())
}

#[tokio::test]
async fn a_program_that_never_ends_takes_too_long() -> TestResult {
    let (folder, git) = stand_in("sleep 1000")?;
    let command = git.command(folder.path(), None);
    pause();

    let error = run("status", command, Vec::new()).await.err();

    assert_eq!(error, Some(GitError::TimedOut));
    Ok(())
}
