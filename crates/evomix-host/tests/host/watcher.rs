//! Situations that a watcher has to cope with.

use std::time::Duration;

use evomix_host::{Event, Session};
use tokio::process::Command;
use tokio::time::sleep;

use crate::TestResult;
use crate::cleanup::{ask, ask_for_process, assert_gone, is_running, watcher_of};
use crate::session::{all_events, assert_events, in_time, start};

/// Sends messages until the session takes no more.
async fn send_until_refused(session: &Session) -> TestResult {
    let sending = async {
        while session.send("say something").is_ok() {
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
    let ended = Event::Ended {
        status: "signal: 15 (SIGTERM)".to_owned(),
        errors: String::new(),
    };

    session.send("close your input")?;
    send_until_refused(&session).await?;
    assert_events(&session, 1, &[ended]).await
}

#[tokio::test]
async fn an_agent_that_has_ended_takes_no_more_messages() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a stubborn child").await?;

    session.send("fail")?;
    send_until_refused(&session).await?;
    // It takes seconds to end the child.
    assert!(is_running(child).await?);
    assert_gone(&[child]).await
}

/// On Linux, nothing can hide from a watcher.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_program_that_keeps_starting_itself_again_does_not_escape() -> TestResult {
    let session = start(None).await?;
    session.send("leave a restless program behind")?;
    assert_events(&session, 1, &[Event::Waiting]).await?;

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

    in_time(session.stop()).await?;
    assert!(!is_running(program).await?);
    Ok(())
}
