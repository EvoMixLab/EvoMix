use std::ffi::{OsStr, OsString};
use std::io;
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use evomix_host::Event;

use crate::cleanup::{ask_for_process, assert_gone, is_running, kill};
use crate::support::{all_events, database, in_time, start, start_in};
use crate::{TestResult, programs};

/// Where the app that stands in for the desktop app keeps its database.
const DATA: &str = "EVOMIX_TEST_DATA";

/// Runs an ignored test as a program of its own, which stands in for the app.
pub fn app(test: &str) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args([test, "--exact", "--ignored", "--nocapture"])
        .kill_on_drop(true);
    Ok(command)
}

#[tokio::test]
#[ignore = "runs until it is killed"]
async fn an_app_with_agents() -> TestResult {
    let data = std::env::var_os(DATA).ok_or("there is no folder for the database")?;
    let store = database(data.as_ref()).await?;
    let mut sessions = Vec::new();
    let mut processes = Vec::new();
    // Several of each kind, because agents that read or write notice at once that the app is gone.
    let states = ["hang", "give your number", "write forever"];
    for state in states.repeat(3) {
        let session = start_in(&store, None).await?;
        let children = [
            "start a child",
            "start a child in its own session",
            "start a child that drops the mark",
            "leave a program behind",
        ];
        for message in children.into_iter().chain([state]) {
            processes.push(ask_for_process(&session, message).await?.to_string());
        }
        sessions.push(session);
    }
    println!("\nprocesses {}", processes.join(" "));
    std::future::pending().await
}

#[tokio::test]
async fn killing_the_app_leaves_no_agent_running() -> TestResult {
    let data = tempfile::tempdir()?;
    let mut app = app("app::an_app_with_agents")?
        .env(DATA, data.path())
        .stdout(Stdio::piped())
        .spawn()?;
    let output = app.stdout.take().ok_or("the app has no output")?;
    let mut lines = BufReader::new(output).lines();
    let mut processes = Vec::new();
    while processes.is_empty() {
        let line = lines.next_line().await?.ok_or("the app has ended")?;
        if let Some(numbers) = line.strip_prefix("processes ") {
            processes = numbers
                .split(' ')
                .map(str::parse)
                .collect::<Result<_, _>>()?;
        }
    }
    for process in &processes {
        assert!(is_running(*process).await?);
    }

    app.kill().await?;
    assert_gone(&processes).await
}

/// Runs an ignored test on a computer that has only these programs, or these before all others.
async fn passes_with(path: impl AsRef<OsStr>, test: &str) -> TestResult<bool> {
    let status = app(test)?.env("PATH", path).status();
    Ok(in_time(status).await??.success())
}

/// A `PATH` in which the `ps` from this folder comes first.
fn path_with(folder: &str) -> TestResult<OsString> {
    let own = std::env::var_os("PATH").ok_or("there is no PATH")?;
    let folders = std::env::split_paths(&own);
    Ok(std::env::join_paths(
        [programs().join(folder)].into_iter().chain(folders),
    )?)
}

#[tokio::test]
#[ignore = "expects that ps is missing"]
async fn an_app_without_ps() {
    let error = start(None).await.err().map(|error| error.to_string());

    assert!(
        error.as_ref().is_some_and(|error| {
            error.ends_with("cannot list the running programs with ps, awk and grep")
        }),
        "{error:?}"
    );
}

#[tokio::test]
async fn an_agent_does_not_start_when_nothing_can_watch_it() -> TestResult {
    assert!(passes_with("/no/such/folder", "app::an_app_without_ps").await?);
    Ok(())
}

#[tokio::test]
#[ignore = "expects the ps from programs/other-times"]
async fn an_app_whose_numbers_are_used_again() -> TestResult {
    let session = start(None).await?;
    let other = ask_for_process(&session, "start a child that drops the mark").await?;

    in_time(session.stop()).await?;
    assert!(is_running(other).await?);
    kill(other).await
}

#[tokio::test]
async fn a_program_that_got_the_number_of_a_child_is_left_alone() -> TestResult {
    let path = path_with("other-times")?;

    assert!(passes_with(path, "app::an_app_whose_numbers_are_used_again").await?);
    Ok(())
}

#[tokio::test]
#[ignore = "expects the ps from programs/ghost"]
async fn an_app_with_a_program_that_never_ends() -> TestResult {
    let session = start(None).await?;
    let ended = Event::Ended {
        status: "some programs that the agent started may still be running".to_owned(),
        errors: String::new(),
    };

    in_time(session.stop()).await?;
    assert_eq!(all_events(&session).await?.last(), Some(&ended));
    Ok(())
}

#[tokio::test]
async fn a_program_that_cannot_be_ended_is_reported() -> TestResult {
    let path = path_with("ghost")?;

    assert!(passes_with(path, "app::an_app_with_a_program_that_never_ends").await?);
    Ok(())
}
