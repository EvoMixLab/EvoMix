use std::path::Path;
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::TestResult;
use crate::cleanup::{ask_for_process, assert_gone, is_running};
use crate::session::{in_time, start};

/// Runs an ignored test as a program of its own, which stands in for the app.
fn app(program: &Path, test: &str) -> Command {
    let mut command = Command::new(program);
    command
        .args([test, "--exact", "--ignored", "--nocapture"])
        .kill_on_drop(true);
    command
}

#[tokio::test]
#[ignore = "runs until it is killed"]
async fn an_app_with_agents() -> TestResult {
    let mut sessions = Vec::new();
    let mut processes = Vec::new();
    // Several of each kind, because agents that read or write notice at once that the app is gone.
    let states = ["hang", "give your number", "write forever"];
    for state in states.repeat(3) {
        let session = start(None).await?;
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

#[tokio::test]
async fn killing_the_app_leaves_no_agent_running() -> TestResult {
    let mut app = app(&std::env::current_exe()?, "app::an_app_with_agents")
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

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "expects a sandbox that hides other programs"]
async fn an_app_that_sees_no_other_programs() -> TestResult {
    let error = start(None).await.err().ok_or("the agent has started")?;
    let expected = "cannot see which programs are running";
    assert!(error.to_string().ends_with(expected), "{error}");
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn an_agent_does_not_start_when_nothing_can_watch_it() -> TestResult {
    let sandbox = "(version 1) (allow default) (deny process-info-pidinfo) \
                   (allow process-info-pidinfo (target self))";
    let app = app(
        &std::env::current_exe()?,
        "app::an_app_that_sees_no_other_programs",
    );

    let status = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", sandbox])
        .arg(app.as_std().get_program())
        .args(app.as_std().get_args())
        .status();
    assert!(in_time(status).await??.success());
    Ok(())
}

#[tokio::test]
#[ignore = "removes its own program"]
async fn an_app_that_is_removed_while_it_runs() -> TestResult {
    let own = std::env::current_exe()?;
    std::fs::remove_file(&own)?;

    let error = start(None).await.err().ok_or("the agent has started")?;
    let expected = format!("EvoMix cannot start its own program {}", own.display());
    assert!(error.to_string().contains(&expected), "{error}");
    Ok(())
}

#[tokio::test]
async fn an_app_that_cannot_start_a_watcher_says_why() -> TestResult {
    let folder = tempfile::tempdir()?;
    let copy = folder.path().join("app");
    // Linux does not start a file that is open for writing. If this program wrote it, a child that
    // another test starts at the same time could hold it open.
    let mut command = Command::new("cp");
    let copied = command.arg(std::env::current_exe()?).arg(&copy).status();
    assert!(copied.await?.success());

    let status = app(&copy, "app::an_app_that_is_removed_while_it_runs").status();
    assert!(in_time(status).await??.success());
    Ok(())
}
