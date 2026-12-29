use std::time::Duration;

use evomix_host::{Event, Session};
use tokio::process::Command;
use tokio::time::sleep;

use crate::TestResult;
use crate::session::{all_events, assert_events, in_time, start, text};

/// Sends a message that the agent answers with a process number.
pub async fn ask_for_process(session: &Session, message: &str) -> TestResult<u32> {
    let mut number = session.events_after(0).await.len();
    session.send(message)?;
    loop {
        for event in in_time(session.events_after(number)).await? {
            number += 1;
            if let Event::Text(text) = event {
                return Ok(text.parse()?);
            }
        }
    }
}

/// What `ps` says about a process.
async fn property(process: u32, name: &str) -> TestResult<String> {
    let mut command = Command::new("ps");
    command.args(["-o", &format!("{name}="), "-p", &process.to_string()]);
    let output = String::from_utf8(command.output().await?.stdout)?;
    Ok(output.trim().to_owned())
}

pub async fn is_running(process: u32) -> TestResult<bool> {
    let state = property(process, "stat").await?;
    Ok(!state.is_empty() && !state.starts_with('Z'))
}

pub async fn kill(process: u32) -> TestResult {
    let process = process.to_string();
    Command::new("kill").args(["-9", &process]).status().await?;
    Ok(())
}

pub async fn assert_gone(processes: &[u32]) -> TestResult {
    for process in processes {
        in_time(async {
            while is_running(*process).await? {
                sleep(Duration::from_millis(50)).await;
            }
            TestResult::Ok(())
        })
        .await??;
    }
    Ok(())
}

/// Stops an agent in this state, and looks for the children that it has started.
async fn assert_stopping_removes_everything(state: &str) -> TestResult {
    let session = start(None).await?;
    let mut processes = Vec::new();
    for message in ["start a child", "start a child in its own session", state] {
        processes.push(ask_for_process(&session, message).await?);
    }

    in_time(session.stop()).await?;
    assert_eq!(session.events_after(0).await.last(), Some(&Event::Stopped));
    for process in processes {
        assert!(!is_running(process).await?, "{process} is still running");
    }
    Ok(())
}

#[tokio::test]
async fn stopping_an_agent_removes_what_it_started() -> TestResult {
    assert_stopping_removes_everything("give your number").await
}

#[tokio::test]
async fn stopping_an_agent_that_hangs_removes_what_it_started() -> TestResult {
    assert_stopping_removes_everything("hang").await
}

#[tokio::test]
async fn an_agent_may_clean_up_when_it_is_stopped() -> TestResult {
    let session = start(None).await?;
    ask_for_process(&session, "clean up when asked").await?;

    in_time(session.stop()).await?;
    assert_eq!(
        all_events(&session).await?[2..],
        [text("cleaned up"), Event::Stopped]
    );
    Ok(())
}

#[tokio::test]
async fn an_agent_stops_when_nobody_holds_its_session() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "hang").await?;

    drop(session);
    assert_gone(&[agent]).await
}

#[tokio::test]
async fn an_agent_that_fails_leaves_nothing_in_its_group() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a child").await?;

    session.send("fail")?;
    assert_gone(&[child]).await
}

#[tokio::test]
async fn a_signal_to_the_whole_group_right_after_the_start_ends_only_the_agent() -> TestResult {
    let session = start(None).await?;
    let ended = Event::Ended {
        status: "signal: 15 (SIGTERM)".to_owned(),
        errors: String::new(),
    };

    session.send("kill its group")?;
    assert_events(&session, 1, &[ended]).await
}

#[tokio::test]
async fn a_signal_to_the_whole_group_leaves_nothing_in_it() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a stubborn child").await?;
    let ended = Event::Ended {
        status: "signal: 15 (SIGTERM)".to_owned(),
        errors: String::new(),
    };

    session.send("kill its group")?;
    assert_events(&session, 3, &[ended]).await?;
    assert_gone(&[child]).await
}

#[tokio::test]
async fn an_agent_does_not_go_on_without_its_watcher() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "hang").await?;
    let watcher = property(agent, "pgid").await?.parse()?;
    let ended = Event::Ended {
        status: "some programs that the agent started may still be running".to_owned(),
        errors: String::new(),
    };

    kill(watcher).await?;
    assert_events(&session, 2, &[ended]).await?;
    assert_gone(&[agent]).await
}

#[tokio::test]
async fn an_agent_does_not_hit_its_watcher_by_name() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "hang").await?;
    let watcher = property(agent, "pgid").await?.parse()?;

    let command = property(watcher, "command").await?;
    assert_eq!(command, r#"/bin/sh -c eval "$SCRIPT""#);
    Ok(())
}

#[tokio::test]
async fn a_program_out_of_reach_does_not_hold_up_the_end() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a child in its own session").await?;
    let ended = Event::Ended {
        status: "exit status: 3".to_owned(),
        errors: "out of memory".to_owned(),
    };

    session.send("fail")?;
    assert_events(&session, 3, &[ended]).await?;
    kill(child).await
}
