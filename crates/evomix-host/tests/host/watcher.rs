//! Situations that a watcher has to cope with.

use std::time::Duration;

use evomix_host::{Event, Session};
use tokio::process::Command;
use tokio::time::sleep;

use crate::TestResult;
use crate::cleanup::{ask, ask_for_process, assert_gone, is_running, watcher_of};
use crate::support::{agent_events, all_events, in_time, say, start};

/// Sends messages until the session takes no more.
async fn send_until_refused(session: &Session) -> TestResult {
    let sending = async {
        while say(session, "say something").await.is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    in_time(sending).await
}

#[tokio::test]
async fn a_signal_that_asks_a_watcher_to_end_has_no_effect() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "give your number").await?;
    let watcher = watcher_of(agent).await?.to_string();

    for signal in ["-HUP", "-INT", "-TERM"] {
        let mut command = Command::new("kill");
        assert!(command.args([signal, &watcher]).status().await?.success());
    }
    assert_eq!(ask(&session, "say something").await?, "something");
    in_time(session.stop()).await?;
    assert_eq!(all_events(&session).await?.last(), Some(&Event::Stopped));
    Ok(())
}

#[tokio::test]
async fn an_agent_that_closes_its_input_is_stopped() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a stubborn child").await?;
    let ended = Event::Ended {
        status: "signal: 15 (SIGTERM)".to_owned(),
        errors: String::new(),
    };

    say(&session, "close your input").await?;
    send_until_refused(&session).await?;
    // It takes seconds to end the child.
    assert!(is_running(child).await?);
    assert_eq!(agent_events(&session).await?[3..], [ended]);
    assert_gone(&[child]).await
}

#[tokio::test]
async fn an_agent_that_has_ended_takes_no_more_messages() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a stubborn child").await?;

    say(&session, "fail").await?;
    send_until_refused(&session).await?;
    // It takes seconds to end the child.
    assert!(is_running(child).await?);
    assert_gone(&[child]).await
}

/// Stops an agent right after it has failed. A child that holds its output open hides the end.
async fn assert_failure_is_reported(messages: &[&str]) -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "give your number").await?;
    ask(&session, "start a stubborn child").await?;
    for message in messages {
        say(&session, message).await?;
    }
    sleep(Duration::from_millis(100)).await;
    // These tests have one thread. While it is busy, the session cannot see that the agent ends.
    while is_running_now(agent)? {
        std::thread::sleep(Duration::from_millis(20));
    }

    in_time(session.stop()).await?;
    let ended = Event::Ended {
        status: "exit status: 3".to_owned(),
        errors: "out of memory".to_owned(),
    };
    assert_eq!(all_events(&session).await?.last(), Some(&ended));
    Ok(())
}

fn is_running_now(process: u32) -> TestResult<bool> {
    let mut command = std::process::Command::new("ps");
    let output = command
        .args(["-o", "stat=", "-p", &process.to_string()])
        .output()?;
    let state = String::from_utf8(output.stdout)?;
    Ok(!state.trim().is_empty() && !state.trim().starts_with('Z'))
}

#[tokio::test]
async fn a_failure_just_before_the_stop_is_reported() -> TestResult {
    assert_failure_is_reported(&["fail soon"]).await
}

/// The watcher notices that nobody reads on before the agent has ended.
#[tokio::test]
async fn a_failure_in_the_middle_of_a_message_is_reported() -> TestResult {
    let more_than_a_pipe_holds = format!("say {}", "x".repeat(400_000));
    assert_failure_is_reported(&["close your input and fail soon", &more_than_a_pipe_holds]).await
}

/// On Linux, nothing can hide from a watcher.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_program_that_keeps_starting_itself_again_does_not_escape() -> TestResult {
    let session = start(None).await?;
    let message = say(&session, "leave a restless program behind").await?;
    in_time(session.events_after(message)).await??;

    in_time(session.stop()).await?;
    let events = all_events(&session).await?;
    assert_eq!(events.last(), Some(&Event::Stopped));
    let number = events.iter().rev().find_map(|event| match event {
        Event::Text(number) => number.parse().ok(),
        _ => None,
    });
    assert!(!is_running(number.ok_or("it got away")?).await?);
    Ok(())
}

/// macOS does not tell who is responsible for `top`, because it runs as root.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_program_of_another_user_is_ended() -> TestResult {
    let session = start(None).await?;
    let program = ask_for_process(&session, "leave a program of another user behind").await?;
    while in_time(crate::cleanup::property(program, "user")).await?? != "root" {
        assert!(is_running(program).await?);
    }

    in_time(session.stop()).await?;
    assert!(!is_running(program).await?);
    Ok(())
}
