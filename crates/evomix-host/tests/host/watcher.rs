//! Situations that a watcher has to cope with.

use std::time::Duration;

use evomix_host::{Event, Session};
use tokio::process::Command;
use tokio::time::sleep;

use crate::TestResult;
use crate::cleanup::{ask, ask_for_process, assert_gone, is_running, watcher_of};
use crate::support::{agent_events, all_events, in_time, say, start, text};

/// Sends messages until the session takes no more.
async fn send_until_refused(session: &Session) -> TestResult {
    let sending = async {
        while say(session, "say something").await.is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    in_time(sending).await
}

/// Returns whether the program was there.
async fn send_signal(signal: &str, program: &str) -> TestResult<bool> {
    let mut command = Command::new("kill");
    Ok(command.args([signal, program]).status().await?.success())
}

#[tokio::test]
async fn a_signal_that_asks_a_watcher_to_end_has_no_effect() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "give your number").await?;
    let watcher = watcher_of(agent).await?.to_string();

    for signal in ["-HUP", "-INT", "-TERM"] {
        assert!(send_signal(signal, &watcher).await?);
    }
    assert_eq!(ask(&session, "say something").await?, "something");
    in_time(session.stop()).await?;
    assert_eq!(all_events(&session).await?.last(), Some(&Event::Stopped));
    Ok(())
}

#[tokio::test]
async fn an_agent_that_is_paused_gets_its_messages_later() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "give your number").await?;
    let agent = agent.to_string();

    assert!(send_signal("-STOP", &agent).await?);
    // Both the pause and the message take a moment to arrive.
    sleep(Duration::from_millis(200)).await;
    say(&session, "say hi").await?;
    sleep(Duration::from_millis(200)).await;
    assert!(send_signal("-CONT", &agent).await?);
    in_time(session.stop()).await?;

    let rest = [text("hi"), Event::Waiting, text("bye"), Event::Stopped];
    let events = agent_events(&session).await?;
    assert_eq!(events[events.len().saturating_sub(4)..], rest);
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
    assert_eq!(all_events(&session).await?.last(), Some(&ended));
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

#[tokio::test]
async fn messages_just_before_the_stop_reach_the_agent() -> TestResult {
    let session = start(None).await?;
    assert_eq!(ask(&session, "measure messages").await?, "measuring");
    // The host first stores what the agent notes, and more comes than all buffers on the way hold.
    // So the stop is noticed before everything is passed on. The agent reads only when it is asked
    // to end.
    say(
        &session,
        &format!("note this and {}", "x".repeat(3_000_000)),
    )
    .await?;
    say(&session, "hello").await?;

    in_time(session.stop()).await?;
    let rest = [text("noted"), text("3000000"), text("5"), Event::Stopped];
    assert_eq!(agent_events(&session).await?[3..], rest);
    Ok(())
}

#[tokio::test]
async fn an_agent_that_reads_no_further_is_stopped() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "hang").await?;
    say(&session, &"x".repeat(3_000_000)).await?;

    in_time(session.stop()).await?;
    assert_eq!(all_events(&session).await?.last(), Some(&Event::Stopped));
    assert_gone(&[agent]).await
}

/// How much a program that the agent has left behind can read of what was meant for the agent.
async fn read_by_another_program(command: &str, end: Event) -> TestResult<usize> {
    let session = start(None).await?;
    say(&session, &format!("{command}\n{}", "x".repeat(3_000_000))).await?;
    if end == Event::Stopped {
        in_time(session.stop()).await?;
    }
    let events = agent_events(&session).await?;
    assert_eq!(events.last(), Some(&end));
    let read = events.iter().rev().find_map(|event| match event {
        Event::Text(read) => read.parse().ok(),
        _ => None,
    });
    Ok(read.ok_or("it has read nothing")?)
}

#[tokio::test]
async fn nothing_is_written_once_the_agent_has_ended() -> TestResult {
    let end = Event::Ended {
        status: "exit status: 0".to_owned(),
        errors: String::new(),
    };
    let (stopped, ended) = (
        read_by_another_program("leave a reader behind when stopped", Event::Stopped),
        read_by_another_program("leave a reader behind", end),
    );
    let (stopped, ended) = tokio::try_join!(stopped, ended)?;

    // The input held this much already when the agent ended.
    assert!(stopped <= 64 * 1024, "{stopped}");
    assert!(ended <= 64 * 1024, "{ended}");
    Ok(())
}

/// Without a free descriptor, it cannot list the running programs.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_watcher_that_sees_nothing_any_more_still_ends_the_agent() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "hang").await?;
    let watcher = watcher_of(agent).await?.to_string();
    let mut limit = Command::new("prlimit");
    limit.args(["--pid", &watcher, "--nofile=3"]);
    assert!(limit.status().await?.success());
    let cause = "Too many open files (os error 24)";
    let ended = Event::Ended {
        status: format!("some programs that the agent started may still be running: {cause}"),
        errors: String::new(),
    };

    in_time(session.stop()).await?;
    assert_eq!(all_events(&session).await?.last(), Some(&ended));
    assert_gone(&[agent]).await
}

/// macOS does not tell who is responsible for `top`, because it runs as root.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_program_of_another_user_is_ended() -> TestResult {
    assert_stopping_ends_top("leave a program of another user behind").await
}

/// Once the agent has ended, nothing leads back to this one, so the watcher has to remember it.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_program_of_another_user_in_its_own_session_is_ended() -> TestResult {
    assert_stopping_ends_top("start a program of another user in its own session").await
}

#[cfg(target_os = "macos")]
async fn assert_stopping_ends_top(message: &str) -> TestResult {
    let session = start(None).await?;
    let program = ask_for_process(&session, message).await?;
    while in_time(crate::cleanup::property(program, "user")).await?? != "root" {
        assert!(is_running(program).await?);
    }

    in_time(session.stop()).await?;
    assert!(!is_running(program).await?);
    Ok(())
}
