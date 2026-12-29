use std::ffi::OsString;
use std::future::Future;
use std::os::unix::ffi::OsStringExt;
use std::time::Duration;

use evomix_host::{Environment, Event, Program, Session, Setup, StartError};
use tokio::time::{sleep, timeout};

use crate::cleanup::{ask, ask_for_process};
use crate::scripted::Scripted;
use crate::{TestResult, programs};

/// Fails a test that would otherwise wait forever.
pub async fn in_time<T>(work: impl Future<Output = T>) -> TestResult<T> {
    let result = timeout(Duration::from_secs(60), work).await;
    Ok(result.map_err(|_| "no result within a minute")?)
}

async fn program() -> TestResult<Program> {
    let path = format!("{}:/usr/bin:/bin", programs().display());
    let environment: Environment = [("PATH", path.as_str()), ("VERSION", "2.0.0")]
        .into_iter()
        .collect();
    Ok(Program::find::<Scripted>(environment).await?)
}

pub async fn start(resume: Option<&str>) -> TestResult<Session> {
    let setup = Setup {
        folder: programs(),
        resume: resume.map(ToOwned::to_owned),
    };
    Ok(Session::start(Scripted, &program().await?, &setup).await?)
}

pub fn text(text: impl Into<String>) -> Event {
    Event::Text(text.into())
}

/// Waits until the agent has written as many events as expected, and compares them.
pub async fn assert_events(session: &Session, after: usize, expected: &[Event]) -> TestResult {
    let mut events = Vec::new();
    while events.len() < expected.len() {
        let more = in_time(session.events_after(after + events.len())).await?;
        if more.is_empty() {
            break;
        }
        events.extend(more);
    }
    assert_eq!(events, expected);
    Ok(())
}

/// All events of a session that ends.
pub async fn all_events(session: &Session) -> TestResult<Vec<Event>> {
    let mut events = Vec::new();
    loop {
        let more = in_time(session.events_after(events.len())).await?;
        if more.is_empty() {
            return Ok(events);
        }
        events.extend(more);
    }
}

#[tokio::test]
async fn an_agent_answers_until_it_is_stopped() -> TestResult {
    let session = start(None).await?;
    let ready = Event::Ready {
        session: "hello".to_owned(),
    };

    assert_events(&session, 0, &[ready]).await?;
    session.send("say something")?;
    assert_events(&session, 1, &[text("something"), Event::Waiting]).await?;
    session.send("ask")?;
    assert_events(&session, 3, &[text("the answer"), Event::Waiting]).await?;
    in_time(session.stop()).await?;
    assert_eq!(
        all_events(&session).await?[5..],
        [text("bye"), Event::Stopped]
    );
    assert!(session.send("say something").is_err());
    Ok(())
}

#[tokio::test]
async fn an_earlier_session_can_be_resumed() -> TestResult {
    let session = start(Some("earlier")).await?;
    let ready = Event::Ready {
        session: "earlier".to_owned(),
    };

    assert_events(&session, 0, &[ready]).await
}

#[tokio::test]
async fn an_agent_gets_its_folder_and_the_environment() -> TestResult {
    let session = start(None).await?;
    let answer = format!("{} 2.0.0 without a home", programs().display());

    session.send("where")?;
    assert_events(&session, 1, &[text(answer), Event::Waiting]).await
}

/// One that got the variables of its watcher would turn another EvoMix that it starts into a watcher.
#[tokio::test]
async fn an_agent_gets_none_of_our_variables() -> TestResult {
    let session = start(None).await?;

    assert_eq!(ask(&session, "count your variables of EvoMix").await?, "0");
    Ok(())
}

#[tokio::test]
async fn an_agent_gets_long_variables_that_are_not_valid_text() -> TestResult {
    let path = format!("{}:/usr/bin:/bin", programs().display());
    let variables = [
        ("PATH", path.into()),
        ("VERSION", "2.0.0".into()),
        ("LONG", OsString::from_vec(vec![0xff; 100_000])),
    ];
    let program = Program::find::<Scripted>(variables.into_iter().collect()).await?;
    let setup = Setup {
        folder: programs(),
        resume: None,
    };
    let session = Session::start(Scripted, &program, &setup).await?;

    let length = ask(&session, "measure your longest variable").await?;
    assert_eq!(length, "100000");
    Ok(())
}

#[tokio::test]
async fn a_folder_that_cannot_be_opened_is_reported() -> TestResult {
    for (folder, expected) in [
        ("/no/such/folder", "No such file or directory (os error 2)"),
        ("/bin/sh", "Not a directory (os error 20)"),
    ] {
        let setup = Setup {
            folder: folder.into(),
            resume: None,
        };
        let result = Session::start(Scripted, &program().await?, &setup).await;
        let Err(StartError::Folder { path, reason }) = result else {
            panic!("{folder} is not a folder");
        };
        assert_eq!(path, setup.folder);
        assert_eq!(reason.to_string(), expected);
    }
    Ok(())
}

#[tokio::test]
async fn an_agent_that_was_removed_in_the_meantime_is_reported() -> TestResult {
    let mut program = program().await?;
    program.path = programs().join("removed-agent");
    let setup = Setup {
        folder: programs(),
        resume: None,
    };

    let result = Session::start(Scripted, &program, &setup).await;
    let Err(StartError::Program { path, reason }) = result else {
        panic!("there is no such program");
    };
    assert_eq!(path, program.path);
    assert_eq!(reason.to_string(), "No such file or directory (os error 2)");
    Ok(())
}

#[tokio::test]
async fn everybody_reads_all_events_at_their_own_pace() -> TestResult {
    let session = start(None).await?;
    let second = session.clone();

    let waiting = tokio::spawn(async move { second.events_after(2).await });
    session.send("say one")?;
    session.send("say two")?;
    assert_eq!(in_time(waiting).await??.first(), Some(&Event::Waiting));
    let expected = [text("one"), Event::Waiting, text("two"), Event::Waiting];
    assert_events(&session, 1, &expected).await?;
    assert_events(&session.clone(), 1, &expected).await
}

#[tokio::test]
async fn text_that_is_not_valid_does_not_end_the_session() -> TestResult {
    let session = start(None).await?;

    session.send("invalid text")?;
    assert_events(&session, 1, &[text("\u{fffd}"), Event::Waiting]).await
}

#[tokio::test]
async fn a_lot_of_text_in_both_directions_does_not_block() -> TestResult {
    let session = start(None).await?;
    let long_text = "x".repeat(1000);

    session.send("write a lot")?;
    for _ in 0..500 {
        session.send(&format!("say {long_text}"))?;
    }
    in_time(async {
        let mut number = 0;
        while number < 1 + 20_001 + 1000 {
            number += session.events_after(number).await.len();
        }
    })
    .await?;
    assert_events(
        &session,
        1 + 20_001 + 998,
        &[text(long_text), Event::Waiting],
    )
    .await
}

#[tokio::test]
async fn an_agent_that_never_stops_writing_leaves_time_for_others() -> TestResult {
    let session = start(None).await?;
    session.send("write forever")?;

    let mut number = 0;
    for turn in 0..200 {
        let events = in_time(session.events_after(number)).await?.len();
        assert!(
            turn == 0 || events < 1000,
            "{events} events before anybody else had a turn"
        );
        number += events;
    }
    Ok(())
}

#[tokio::test]
async fn an_agent_that_fails_says_why() -> TestResult {
    for (message, status, errors) in [
        ("fail", "exit status: 3", "out of memory"),
        ("crash", "signal: 9 (SIGKILL)", ""),
    ] {
        let session = start(None).await?;
        let ended = Event::Ended {
            status: status.to_owned(),
            errors: errors.to_owned(),
        };

        session.send(message)?;
        assert_eq!(all_events(&session).await?[1..], [ended]);
        assert!(session.send("say something").is_err());
    }
    Ok(())
}

#[tokio::test]
async fn nothing_that_an_agent_wrote_before_it_failed_is_lost() -> TestResult {
    let session = start(None).await?;

    session.send("write a lot")?;
    session.send("fail")?;
    assert_eq!(all_events(&session).await?.len(), 1 + 20_001 + 1);
    Ok(())
}

#[tokio::test]
async fn debug_output_does_not_show_what_was_said() -> TestResult {
    let session = start(Some("secret identifier")).await?;
    session.send("say secret words")?;
    let ready = Event::Ready {
        session: "secret identifier".to_owned(),
    };
    assert_events(&session, 0, &[ready, text("secret words"), Event::Waiting]).await?;

    let shown = format!("{session:?}");
    assert!(!shown.contains("secret"), "{shown}");
    Ok(())
}

#[tokio::test]
async fn a_failure_just_before_the_stop_is_reported() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "give your number").await?;
    session.send("fail soon")?;
    sleep(Duration::from_millis(100)).await;
    // This test has one thread. While it is busy, the session cannot see that the agent ends.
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
