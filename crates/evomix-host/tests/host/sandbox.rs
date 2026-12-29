//! An app in a sandbox of macOS, which takes away what a watcher needs.

use evomix_host::Event;
use tokio::process::Command;

use crate::TestResult;
use crate::app::app;
use crate::cleanup::{ask_for_process, is_running, kill};
use crate::session::{all_events, in_time, start};

/// Runs an ignored test with these rules. Returns whether it passes, and what it prints.
async fn run_with(rules: &str, test: &str) -> TestResult<(bool, String)> {
    let app = app(&std::env::current_exe()?, test);
    let mut sandbox = Command::new("/usr/bin/sandbox-exec");
    sandbox
        .args(["-p", &format!("(version 1) (allow default) {rules}")])
        .arg(app.as_std().get_program())
        .args(app.as_std().get_args())
        .kill_on_drop(true);
    let output = in_time(sandbox.output()).await??;
    Ok((output.status.success(), String::from_utf8(output.stdout)?))
}

#[tokio::test]
#[ignore = "expects that it sees no other programs"]
async fn an_app_that_sees_no_other_programs() -> TestResult {
    let error = start(None).await.err().ok_or("the agent has started")?;
    let expected = "cannot see which programs are running";
    assert!(error.to_string().ends_with(expected), "{error}");
    Ok(())
}

#[tokio::test]
async fn an_agent_does_not_start_when_nothing_can_watch_it() -> TestResult {
    let rules = "(deny process-info-pidinfo) (allow process-info-pidinfo (target self))";
    let (passed, text) = run_with(rules, "sandbox::an_app_that_sees_no_other_programs").await?;
    assert!(passed, "{text}");
    Ok(())
}

#[tokio::test]
#[ignore = "expects that it cannot end other programs"]
async fn an_app_that_cannot_end_other_programs() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a child").await?;
    println!("\nleft {child}");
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
    let rules = "(deny signal) (allow signal (target self))";
    let (passed, text) = run_with(rules, "sandbox::an_app_that_cannot_end_other_programs").await?;

    let left = text.lines().find_map(|line| line.strip_prefix("left "));
    let left = left.ok_or(text.as_str())?.parse()?;
    let is_left = is_running(left).await?;
    kill(left).await?;
    assert!(passed && is_left, "{text}");
    Ok(())
}
