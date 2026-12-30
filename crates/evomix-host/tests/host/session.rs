use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

use evomix_host::{Event, NewSession, Program, Session, StartError, StoreError};

use crate::cleanup::ask;
use crate::scripted::Scripted;
use crate::support::{
    STARTED, all_events, assert_events, database, history, in_time, new_session, program, ready,
    said, say, start, start_in, text,
};
use crate::{TestResult, programs};

#[tokio::test]
async fn an_agent_answers_until_it_is_stopped() -> TestResult {
    let session = start(None).await?;

    let first = [said("nothing"), ready("hello"), Event::Waiting];
    assert_events(&session, 0, &first).await?;
    let number = say(&session, "say something").await?;
    let answer = [said("say something"), text("something"), Event::Waiting];
    assert_events(&session, number - 1, &answer).await?;
    let number = say(&session, "ask").await?;
    let answer = [said("ask"), text("the answer"), Event::Waiting];
    assert_events(&session, number - 1, &answer).await?;
    in_time(session.stop()).await?;
    assert_eq!(
        all_events(&session).await?[9..],
        [text("bye"), Event::Stopped]
    );
    assert!(say(&session, "say something").await.is_err());
    Ok(())
}

#[tokio::test]
async fn an_earlier_session_can_be_resumed() -> TestResult {
    let session = start(Some("earlier")).await?;

    let first = [said("nothing"), ready("earlier"), Event::Waiting];
    assert_events(&session, 0, &first).await
}

#[tokio::test]
async fn an_agent_gets_its_folder_and_the_environment() -> TestResult {
    let session = start(None).await?;
    let answer = format!("{} 2.0.0 without a home", programs().display());

    let number = say(&session, "where").await?;
    let answer = [said("where"), text(answer), Event::Waiting];
    assert_events(&session, number - 1, &answer).await
}

/// One that got the variables of its watcher would turn another EvoMix that it starts into a watcher.
#[tokio::test]
async fn an_agent_gets_none_of_our_variables() -> TestResult {
    let session = start(None).await?;

    assert_eq!(
        ask(&session, "how many variables are from EvoMix").await?,
        "0"
    );
    Ok(())
}

#[tokio::test]
async fn an_agent_gets_long_variables_that_are_not_valid_text() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let path = format!("{}:/usr/bin:/bin", programs().display());
    let variables = [
        ("PATH", path.into()),
        ("VERSION", "2.0.0".into()),
        ("LONG", OsString::from_vec(vec![0xff; 100_000])),
    ];
    let program = Program::find::<Scripted>(variables.into_iter().collect()).await?;
    let new = new_session("nothing");
    let session = Session::start(Scripted::default(), &program, &new, None, &store).await?;

    let length = ask(&session, "measure your longest variable").await?;
    assert_eq!(length, "100000");
    Ok(())
}

#[tokio::test]
async fn a_folder_that_cannot_be_opened_is_reported() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    for (folder, expected) in [
        ("/no/such/folder", "No such file or directory (os error 2)"),
        ("/bin/sh", "Not a directory (os error 20)"),
    ] {
        let new = NewSession {
            folder: folder.into(),
            ..new_session("nothing")
        };
        let agent = Scripted::default();
        let result = Session::start(agent, &program().await?, &new, None, &store).await;
        let Err(StartError::Folder { path, reason }) = result else {
            panic!("{folder} is not a folder");
        };
        assert_eq!(path, new.folder);
        assert_eq!(reason.to_string(), expected);
    }
    assert!(store.sessions_after(0).await.is_empty());
    Ok(())
}

#[tokio::test]
async fn an_agent_that_was_removed_in_the_meantime_is_reported() -> TestResult {
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let mut program = program().await?;
    program.path = programs().join("removed-agent");

    let new = new_session("nothing");
    let result = Session::start(Scripted::default(), &program, &new, None, &store).await;
    let Err(StartError::Program { path, reason }) = result else {
        panic!("there is no such program");
    };
    assert_eq!(path, program.path);
    assert_eq!(reason.to_string(), "No such file or directory (os error 2)");
    assert!(store.sessions_after(0).await.is_empty());
    Ok(())
}

#[tokio::test]
async fn everybody_reads_all_events_at_their_own_pace() -> TestResult {
    let session = start(None).await?;
    let second = session.clone();

    let waiting = tokio::spawn(async move { second.events_after(STARTED + 3).await });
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
    assert_events(&session, STARTED, &expected).await?;
    assert_events(&session.clone(), STARTED, &expected).await
}

#[tokio::test]
async fn text_that_is_not_valid_does_not_end_the_session() -> TestResult {
    let session = start(None).await?;

    say(&session, "invalid text").await?;
    let answer = [said("invalid text"), text("\u{fffd}"), Event::Waiting];
    assert_events(&session, STARTED, &answer).await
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
        while answers.len() < 20_000 + 500 {
            for entry in session.events_after(number).await? {
                number = entry.number;
                if matches!(entry.event, Event::Text(_)) {
                    answers.push(entry.event);
                }
            }
        }
        Ok::<_, StoreError>(())
    })
    .await??;
    assert_eq!(answers[20_000..], vec![text(long_text); 500]);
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
    in_time(other.events_after(STARTED - 1)).await??;
    let number = say(&other, "say one").await?;
    let answer = [said("say one"), text("one"), Event::Waiting];
    assert_events(&other, number - 1, &answer).await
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
        assert_eq!(all_events(&session).await?[3..], [said(message), ended]);
        assert!(say(&session, "say something").await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn nothing_that_an_agent_wrote_before_it_failed_is_lost() -> TestResult {
    let session = start(None).await?;

    say(&session, "write a lot").await?;
    say(&session, "fail").await?;
    let events = history(&session).await?;
    let texts = events.iter().map(|entry| &entry.event);
    let texts = texts.filter(|event| matches!(event, Event::Text(_)));
    assert_eq!(texts.count(), 20_000);
    Ok(())
}

#[tokio::test]
async fn debug_output_does_not_show_what_was_said() -> TestResult {
    let session = start(Some("secret identifier")).await?;
    say(&session, "say secret words").await?;
    let events = [
        said("nothing"),
        ready("secret identifier"),
        Event::Waiting,
        said("say secret words"),
        text("secret words"),
        Event::Waiting,
    ];
    assert_events(&session, 0, &events).await?;

    let shown = format!("{:?}", *session);
    assert!(!shown.contains("secret"), "{shown}");
    Ok(())
}
