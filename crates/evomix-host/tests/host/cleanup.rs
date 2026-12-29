use std::time::Duration;

use evomix_host::{Event, Session};
use tokio::process::Command;
use tokio::time::sleep;

use crate::TestResult;
use crate::support::{
    agent_events, all_events, database, in_time, ready, say, start, start_in, text,
};

/// Sends a message that the agent answers with a process number.
pub async fn ask_for_process(session: &Session, message: &str) -> TestResult<u32> {
    Ok(ask(session, message).await?.parse()?)
}

async fn ask(session: &Session, message: &str) -> TestResult<String> {
    let mut number = say(session, message).await?;
    loop {
        for entry in in_time(session.events_after(number)).await?? {
            number = entry.number;
            if let Event::Text(text) = entry.event {
                return Ok(text);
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
    let children = [
        "start a child",
        "start a child in its own session",
        "start a child that drops the mark",
        "leave a program behind",
    ];
    for message in children.into_iter().chain([state]) {
        processes.push(ask_for_process(&session, message).await?);
    }

    in_time(session.stop()).await?;
    assert_eq!(all_events(&session).await?.last(), Some(&Event::Stopped));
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
        all_events(&session).await?[3..],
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
async fn an_agent_that_fails_leaves_nothing_behind() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a child").await?;
    let left_behind = ask_for_process(&session, "leave a program behind").await?;

    say(&session, "fail").await?;
    assert_gone(&[child, left_behind]).await
}

/// Linux is left out, because a new title wipes the variables there, which is a known limit.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_program_that_renames_itself_is_still_found() -> TestResult {
    let session = start(None).await?;
    let renamed = ask_for_process(&session, "leave a renamed program behind").await?;

    in_time(session.stop()).await?;
    assert!(!is_running(renamed).await?, "it is still running");
    Ok(())
}

#[tokio::test]
async fn a_program_that_only_names_the_mark_is_left_alone() -> TestResult {
    let session = start(None).await?;
    let mark = ask(&session, "give your mark").await?;
    // Such as a `grep` for the mark. It is not a part of the session.
    let mut bystander = Command::new("perl")
        .args(["-e", "sleep 60", "--", &mark])
        .kill_on_drop(true)
        .spawn()?;

    in_time(session.stop()).await?;
    assert!(bystander.try_wait()?.is_none(), "it was ended");
    Ok(())
}

#[tokio::test]
async fn stopping_an_agent_leaves_the_others_alone() -> TestResult {
    let session = start(None).await?;
    let other = start(None).await?;
    let child = ask_for_process(&other, "leave a program behind").await?;

    in_time(session.stop()).await?;
    assert!(is_running(child).await?);
    in_time(other.stop()).await?;
    assert!(!is_running(child).await?);
    Ok(())
}

#[tokio::test]
async fn an_agent_that_leaves_its_group_is_still_stopped() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "leave its group").await?;

    in_time(session.stop()).await?;
    assert_eq!(all_events(&session).await?.last(), Some(&Event::Stopped));
    assert!(!is_running(agent).await?);
    Ok(())
}

#[tokio::test]
async fn a_signal_to_the_whole_group_right_after_the_start_ends_only_the_agent() -> TestResult {
    let data = tempfile::tempdir()?;
    let session = start_in(&database(data.path()).await?, None).await?;
    let ended = Event::Ended {
        status: "signal: 15 (SIGTERM)".to_owned(),
        errors: String::new(),
    };

    say(&session, "kill its group").await?;
    assert_eq!(agent_events(&session).await?, [ready("hello"), ended]);
    Ok(())
}

#[tokio::test]
async fn a_signal_to_the_whole_group_leaves_nothing_in_it() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "start a stubborn child").await?;
    let ended = Event::Ended {
        status: "signal: 15 (SIGTERM)".to_owned(),
        errors: String::new(),
    };

    say(&session, "kill its group").await?;
    assert_eq!(agent_events(&session).await?[3..], [ended]);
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
    assert_eq!(agent_events(&session).await?[2..], [ended]);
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
    let child = ask_for_process(&session, "leave a program out of reach").await?;
    let ended = Event::Ended {
        status: "exit status: 3".to_owned(),
        errors: "out of memory".to_owned(),
    };

    say(&session, "fail").await?;
    assert_eq!(agent_events(&session).await?[3..], [ended]);
    kill(child).await
}

#[tokio::test]
async fn a_program_out_of_reach_that_never_stops_writing_does_not_hold_up_the_end() -> TestResult {
    let session = start(None).await?;
    let child = ask_for_process(&session, "leave a writing program out of reach").await?;

    say(&session, "fail").await?;
    // There is no number that high, so this returns when the session is over.
    in_time(session.events_after(u64::MAX)).await??;
    // Nobody reads its output any more, which ends it.
    assert_gone(&[child]).await
}
