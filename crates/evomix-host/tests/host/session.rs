use std::time::Duration;

use evomix_host::{Event, Session, Setup, StartError, StoreError};
use tokio::time::sleep;

use crate::cleanup::ask_for_process;
use crate::scripted::{Scripted, Told};
use crate::support::{
    all_events, assert_events, database, history, in_time, program, ready, said, say, start,
    start_in, text,
};
use crate::{TestResult, programs};

#[tokio::test]
async fn an_agent_answers_until_it_is_stopped() -> TestResult {
    let session = start(None).await?;

    assert_events(&session, 0, &[ready("hello")]).await?;
    say(&session, "say something").await?;
    let answer = [said("say something"), text("something"), Event::Waiting];
    assert_events(&session, 1, &answer).await?;
    say(&session, "ask").await?;
    let answer = [said("ask"), text("the answer"), Event::Waiting];
    assert_events(&session, 4, &answer).await?;
    in_time(session.stop()).await?;
    assert_eq!(
        all_events(&session).await?[7..],
        [text("bye"), Event::Stopped]
    );
    assert!(say(&session, "say something").await.is_err());
    Ok(())
}

#[tokio::test]
async fn an_agent_is_told_the_variables_that_mark_its_session() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let setup = Setup {
        folder: programs(),
        resume: None,
    };
    let session = Session::start(Told, &program().await?, &setup, &store).await?;
    let started = in_time(session.events_after(0)).await??;

    let number = say(&session, "give your mark").await?;
    let answer = in_time(session.events_after(number)).await??;

    let Some(Event::Text(mark)) = answer.first().map(|entry| &entry.event) else {
        return Err(format!("no mark: {answer:?}").into());
    };
    let value = mark.strip_prefix("EVOMIX_SESSION=").ok_or("no mark")?;
    let told = format!("EVOMIX_SESSION={value} EVOMIX_SESSION_CHECK={value}");
    let first = started.first().map(|entry| entry.event.clone());
    assert_eq!(first, Some(ready(&told)));
    Ok(())
}

#[tokio::test]
async fn an_earlier_session_can_be_resumed() -> TestResult {
    let session = start(Some("earlier")).await?;

    assert_events(&session, 0, &[ready("earlier")]).await
}

#[tokio::test]
async fn an_agent_gets_its_folder_and_the_environment() -> TestResult {
    let session = start(None).await?;
    let answer = format!("{} 2.0.0 without a home", programs().display());

    say(&session, "where").await?;
    assert_events(&session, 1, &[said("where"), text(answer), Event::Waiting]).await
}

#[tokio::test]
async fn a_folder_that_cannot_be_opened_is_reported() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    for (folder, expected) in [
        ("/no/such/folder", "No such file or directory (os error 2)"),
        ("/bin/sh", "Not a directory (os error 20)"),
    ] {
        let setup = Setup {
            folder: folder.into(),
            resume: None,
        };
        let result = Session::start(Scripted, &program().await?, &setup, &store).await;
        let Err(StartError::Folder { path, reason }) = result else {
            panic!("{folder} is not a folder");
        };
        assert_eq!(path, setup.folder);
        assert_eq!(reason.to_string(), expected);
    }
    assert!(store.sessions().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn an_agent_that_was_removed_in_the_meantime_is_reported() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let mut program = program().await?;
    program.path = programs().join("removed-agent");
    let setup = Setup {
        folder: programs(),
        resume: None,
    };

    let result = Session::start(Scripted, &program, &setup, &store).await;
    let Err(StartError::Program { path, reason }) = result else {
        panic!("there is no such program");
    };
    assert_eq!(path, program.path);
    assert_eq!(reason.to_string(), "No such file or directory (os error 2)");
    assert!(store.sessions().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn everybody_reads_all_events_at_their_own_pace() -> TestResult {
    let session = start(None).await?;
    let second = session.clone();

    let waiting = tokio::spawn(async move { second.events_after(3).await });
    say(&session, "say one").await?;
    let next = in_time(waiting).await???;
    assert_eq!(
        next.first().map(|entry| &entry.event),
        Some(&Event::Waiting)
    );
    say(&session, "say two").await?;
    let expected = [
        said("say one"),
        text("one"),
        Event::Waiting,
        said("say two"),
        text("two"),
        Event::Waiting,
    ];
    assert_events(&session, 1, &expected).await?;
    assert_events(&session.clone(), 1, &expected).await
}

#[tokio::test]
async fn text_that_is_not_valid_does_not_end_the_session() -> TestResult {
    let session = start(None).await?;

    say(&session, "invalid text").await?;
    let answer = [said("invalid text"), text("\u{fffd}"), Event::Waiting];
    assert_events(&session, 1, &answer).await
}

#[tokio::test]
async fn a_lot_of_text_in_both_directions_does_not_block() -> TestResult {
    let session = start(None).await?;
    let long_text = "x".repeat(1000);

    say(&session, "write a lot").await?;
    for _ in 0..500 {
        say(&session, &format!("say {long_text}")).await?;
    }
    let mut answers = Vec::new();
    let mut number = 0;
    in_time(async {
        while answers.len() < 1 + 20_001 + 1000 {
            for entry in session.events_after(number).await? {
                number = entry.number;
                if !matches!(entry.event, Event::Message { .. }) {
                    answers.push(entry.event);
                }
            }
        }
        Ok::<_, StoreError>(())
    })
    .await??;
    assert_eq!(number, 1 + 20_001 + 1000 + 501);
    assert_eq!(
        answers[1 + 20_001 + 998..],
        [text(long_text), Event::Waiting]
    );
    Ok(())
}

#[tokio::test]
async fn an_agent_that_never_stops_writing_leaves_time_for_others() -> TestResult {
    let session = start(None).await?;
    say(&session, "write forever").await?;

    // A task of its own, as in the app, because Tokio gives the body of a test a turn less often.
    let reader = session.clone();
    let reads = tokio::spawn(async move {
        let mut number = 0;
        let mut sizes = Vec::new();
        for _ in 0..200 {
            let events = reader.events_after(number).await?.len();
            number += events as u64;
            sizes.push(events);
        }
        Ok::<_, StoreError>(sizes)
    });
    let most = in_time(reads).await???[1..].iter().copied().max();
    assert!(
        most.is_some_and(|events| events < 1000),
        "{most:?} events before anybody else had a turn"
    );
    Ok(())
}

#[tokio::test]
async fn an_agent_that_never_stops_writing_does_not_hold_up_another_session() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let writer = start_in(&store, None).await?;
    say(&writer, "write forever").await?;

    let other = start_in(&store, None).await?;
    in_time(other.events_after(0)).await??;
    say(&other, "say one").await?;
    assert_events(&other, 1, &[said("say one"), text("one"), Event::Waiting]).await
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

        say(&session, message).await?;
        assert_eq!(all_events(&session).await?[1..], [said(message), ended]);
        assert!(say(&session, "say something").await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn nothing_that_an_agent_wrote_before_it_failed_is_lost() -> TestResult {
    let session = start(None).await?;

    say(&session, "write a lot").await?;
    say(&session, "fail").await?;
    assert_eq!(history(&session).await?.len(), 1 + 2 + 20_001 + 1);
    Ok(())
}

#[tokio::test]
async fn debug_output_does_not_show_what_was_said() -> TestResult {
    let session = start(Some("secret identifier")).await?;
    say(&session, "say secret words").await?;
    let ready = Event::Ready {
        session: "secret identifier".to_owned(),
    };
    let events = [
        ready,
        said("say secret words"),
        text("secret words"),
        Event::Waiting,
    ];
    assert_events(&session, 0, &events).await?;

    let shown = format!("{:?}", *session);
    assert!(!shown.contains("secret"), "{shown}");
    Ok(())
}

#[tokio::test]
async fn a_failure_just_before_the_stop_is_reported() -> TestResult {
    let session = start(None).await?;
    let agent = ask_for_process(&session, "give your number").await?;
    say(&session, "fail soon").await?;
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
