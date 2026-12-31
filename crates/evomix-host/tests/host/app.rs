use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use evomix_host::Event;

use crate::TestResult;
use crate::cleanup::{ask_for_process, assert_gone, is_running};
use crate::support::{all_events, database, in_time, start_in};

/// Where the app that stands in for the desktop app keeps its database.
const DATA: &str = "EVOMIX_TEST_DATA";

/// Runs an ignored test as a program of its own, which stands in for the app.
pub fn app(program: &Path, test: &str) -> Command {
    let mut command = Command::new(program);
    command
        .args([test, "--exact", "--ignored", "--nocapture"])
        .kill_on_drop(true);
    command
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

/// Starts an app with agents, and waits for the numbers of all their programs.
async fn start_app(program: &Path, data: &Path) -> TestResult<(Child, Vec<u32>)> {
    let mut app = app(program, "app::an_app_with_agents")
        .env(DATA, data)
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let output = app.stdout.take().ok_or("the app has no output")?;
    let mut lines = BufReader::new(output).lines();
    loop {
        let line = lines.next_line().await?.ok_or("the app has ended")?;
        if let Some(numbers) = line.strip_prefix("processes ") {
            let processes: Result<Vec<_>, _> = numbers.split(' ').map(str::parse).collect();
            return Ok((app, processes?));
        }
    }
}

#[tokio::test]
async fn killing_the_app_leaves_no_agent_running() -> TestResult {
    let data = tempfile::tempdir()?;
    let (app, processes) = start_app(&std::env::current_exe()?, data.path()).await?;
    for process in &processes {
        assert!(is_running(*process).await?);
    }

    // A program that kills an app often kills its whole process group.
    let group = app.id().ok_or("the app has ended")?.to_string();
    let mut command = Command::new("sh");
    command.args(["-c", r#"kill -9 "-$0""#, &group]);
    assert!(command.status().await?.success());
    assert_gone(&processes).await
}

/// People do this to an app that hangs.
#[tokio::test]
async fn killing_all_programs_with_the_name_of_the_app_leaves_no_agent_running() -> TestResult {
    let folder = tempfile::tempdir()?;
    // Nothing else on this computer has this name.
    let name = folder.path().file_name().and_then(OsStr::to_str);
    let name = name.ok_or("the folder has no name")?.replace('.', "");
    let program = copy_of_this_program(folder.path(), &name).await?;
    let (_app, processes) = start_app(&program, folder.path()).await?;

    let path = program.to_str().ok_or("the path is not text")?;
    let by_path = Command::new("pkill").args(["-9", "-f", path]).status();
    assert!(by_path.await?.success());
    Command::new("pkill").args(["-9", &name]).status().await?;
    assert_gone(&processes).await
}

async fn copy_of_this_program(folder: &Path, name: &str) -> TestResult<PathBuf> {
    let copy = folder.join(name);
    // Linux does not start a file that is open for writing. If this program wrote it, a child that
    // another test starts at the same time could hold it open.
    let mut command = Command::new("cp");
    let copied = command.arg(std::env::current_exe()?).arg(&copy).status();
    assert!(copied.await?.success());
    Ok(copy)
}

/// Starts an agent that cannot run, and returns what its conversation says about that.
pub async fn failure() -> TestResult<String> {
    let data = tempfile::tempdir()?;
    let session = start_in(&database(data.path()).await?, None).await?;
    match &all_events(&session).await?[..] {
        [_, Event::Failed(reason), Event::Waiting] => Ok(reason.clone()),
        other => Err(format!("{other:?}").into()),
    }
}

#[tokio::test]
#[ignore = "removes its own program"]
async fn an_app_that_is_removed_while_it_runs() -> TestResult {
    let own = std::env::current_exe()?;
    std::fs::remove_file(&own)?;

    let failure = failure().await?;
    let expected = format!("EvoMix cannot start its own program {}", own.display());
    assert!(failure.contains(&expected), "{failure}");
    Ok(())
}

/// Linux does not find a program that was replaced, so the message is the one above.
#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "replaces its own program"]
async fn an_app_that_is_replaced_while_it_runs() -> TestResult {
    let own = std::env::current_exe()?;
    let permissions = std::fs::metadata(&own)?.permissions();
    std::fs::remove_file(&own)?;
    std::fs::write(&own, "#!/bin/sh\necho 'something else' >&2; exit 3\n")?;
    std::fs::set_permissions(&own, permissions)?;

    let failure = failure().await?;
    let expected = "exit status: 3\nsomething else";
    assert!(failure.ends_with(expected), "{failure}");
    Ok(())
}

#[tokio::test]
async fn an_app_that_cannot_start_a_watcher_says_why() -> TestResult {
    let folder = tempfile::tempdir()?;
    for name in [
        "an_app_that_is_removed_while_it_runs",
        #[cfg(target_os = "macos")]
        "an_app_that_is_replaced_while_it_runs",
    ] {
        let copy = copy_of_this_program(folder.path(), name).await?;
        let status = app(&copy, &format!("app::{name}")).status();
        assert!(in_time(status).await??.success());
    }
    Ok(())
}
