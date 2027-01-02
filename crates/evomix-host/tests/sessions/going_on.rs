//! A conversation goes on after its agent is gone, and the agent knows every message.

use std::path::Path;
use std::time::{Duration, Instant};

use evomix_host::{Event, Host, NewSession, SessionState};
use tokio::time::sleep;

use crate::TestResult;
use crate::support::{
    Computer, events_until, failed, opened, run_sql, said, say, taken, text, until, until_event,
};

/// A session whose agent has answered its first message.
async fn answered() -> TestResult<(Computer, Host, NewSession)> {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say one");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    Ok((computer, host, new))
}

#[tokio::test]
async fn a_message_goes_on_with_the_same_session() -> TestResult {
    let (computer, host, new) = answered().await?;
    let thread = computer.first_thread()?;
    host.stop(&new.id).await;
    say(&host, &new.id, "say two").await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    say(&host, &new.id, "crash").await?;
    until(&host, &new.id, SessionState::Failed, false).await?;
    say(&host, &new.id, "say three").await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    host.close().await;
    // As if the host had died.
    run_sql(&computer, "UPDATE session SET running = 1").await?;
    let host = computer.host().await?;
    say(&host, &new.id, "say four").await?;

    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    let ready = || Event::Ready {
        session: thread.clone(),
    };
    let ended = Event::Ended {
        status: "exit status: 3".to_owned(),
        errors: "out of memory".to_owned(),
    };
    let expected = [
        &[
            said("say one"),
            ready(),
            taken(1),
            text("one"),
            Event::Waiting,
        ][..],
        &[Event::Stopped],
        &[
            said("say two"),
            ready(),
            taken(7),
            text("two"),
            Event::Waiting,
        ],
        &[said("crash"), taken(12), text("half of"), ended],
        &[
            said("say three"),
            ready(),
            taken(16),
            text("three"),
            Event::Waiting,
        ],
        &[Event::Stopped, Event::Interrupted],
        &[
            said("say four"),
            ready(),
            taken(23),
            text("four"),
            Event::Waiting,
        ],
    ];
    assert_eq!(events, expected.concat());
    let resumed = || opened(Some(&thread));
    let expected = [opened(None), resumed(), resumed(), resumed()];
    assert_eq!(computer.opened()?, expected);
    let messages = ["say one", "say two", "crash", "say three", "say four"];
    assert_eq!(computer.known(&thread)?, messages);
    assert_eq!(host.sessions_after(0).await.sessions[0].title, "say one");
    Ok(())
}

#[tokio::test]
async fn the_agent_gets_only_what_it_has_not_taken() -> TestResult {
    for (message, known) in [
        ("overlook", &["say one", "overlook\n\nsay two"][..]),
        ("wait", &["say one", "wait", "say two"]),
        ("crash early", &["say one", "crash early\n\nsay two"]),
        ("crash", &["say one", "crash", "say two"]),
    ] {
        let (computer, host, new) = answered().await?;
        say(&host, &new.id, message).await?;
        if message == "wait" {
            until_event(&host, &new.id, &text("ok")).await?;
        }
        if message.starts_with("crash") {
            until(&host, &new.id, SessionState::Failed, false).await?;
        } else {
            host.stop(&new.id).await;
            until(&host, &new.id, SessionState::Stopped, false).await?;
        }

        say(&host, &new.id, "say two").await?;

        until(&host, &new.id, SessionState::Finished, true).await?;
        let thread = computer.first_thread()?;
        assert_eq!(computer.known(&thread)?, known, "{message}");
        let resumed = opened(Some(&thread));
        assert_eq!(computer.opened()?[1..], [resumed], "{message}");
    }
    Ok(())
}

#[tokio::test]
async fn a_refused_message_arrives_with_the_next_one() -> TestResult {
    let (computer, host, new) = answered().await?;
    say(&host, &new.id, "refuse").await?;
    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
    let reason = "Codex refused the message.\nSend the message again.\nit cannot be taken";
    let expected = [
        said("refuse"),
        failed(reason),
        Event::Waiting,
        Event::Stopped,
    ];
    assert_eq!(events[5..], expected);

    say(&host, &new.id, "say two").await?;

    until(&host, &new.id, SessionState::Finished, true).await?;
    let known = computer.known(&computer.first_thread()?)?;
    assert_eq!(known, ["say one", "refuse\n\nsay two"]);
    Ok(())
}

/// It answers the second message, so nothing else would show that the first one is still open.
#[tokio::test]
async fn a_session_is_not_finished_while_the_agent_misses_a_message() -> TestResult {
    let (computer, host, new) = answered().await?;
    say(&host, &new.id, "overlook").await?;
    say(&host, &new.id, "say two").await?;

    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;

    let missed = "Codex has not got every message.\n\
                  Send a message to start Codex again. It then gets everything that it has missed.";
    let end = [text("two"), failed(missed), Event::Waiting, Event::Stopped];
    assert!(events.ends_with(&end), "{events:?}");
    say(&host, &new.id, "say three").await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    let known = computer.known(&computer.first_thread()?)?;
    let last = "overlook\n\nsay two\n\nsay three";
    assert_eq!(known, ["say one", "say two", last]);
    Ok(())
}

/// Otherwise it would have forgotten the conversation, and nobody would know.
#[tokio::test]
async fn an_agent_that_has_lost_its_session_never_starts_fresh() -> TestResult {
    let (computer, host, new) = answered().await?;
    let thread = computer.first_thread()?;
    host.stop(&new.id).await;
    std::fs::remove_file(computer.codex_home().join("threads").join(&thread))?;

    let reason = format!(
        "Codex cannot go on with this session.\n\
         Send the message again, or start a new session.\nno rollout found for {thread}"
    );
    for message in ["say two", "say three"] {
        say(&host, &new.id, message).await?;
        let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
        let expected = [
            said(message),
            failed(&reason),
            Event::Waiting,
            Event::Stopped,
        ];
        assert_eq!(events[events.len() - 4..], expected);
    }
    let resumed = || opened(Some(&thread));
    assert_eq!(computer.opened()?[1..], [resumed(), resumed()]);
    Ok(())
}

#[tokio::test]
async fn stopping_works_while_the_agent_is_still_looked_for() -> TestResult {
    let computer = Computer::new(&[])?;
    let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/host/programs/hanging-shell");
    let host = computer.host_with(&shell).await?;
    host.trust(&computer.project()).await?;
    let new = computer.session("s", "one");
    let begin = Instant::now();

    host.start(new.clone()).await?;
    assert_eq!(say(&host, &new.id, "two").await?, 2);
    host.stop(&new.id).await;

    assert!(
        begin.elapsed() < Duration::from_secs(5),
        "it waited for the shell"
    );
    let events = events_until(&host, &new.id, SessionState::Stopped, false).await?;
    assert_eq!(events, [said("one"), said("two"), Event::Stopped]);
    Ok(())
}

#[tokio::test]
async fn a_message_to_a_stopping_agent_starts_it_again() -> TestResult {
    let (computer, host, new) = answered().await?;
    // It takes this only after a second, while it is already stopping.
    say(&host, &new.id, "think").await?;

    let message = async {
        sleep(Duration::from_millis(200)).await;
        say(&host, &new.id, "say two").await
    };
    let ((), number) = tokio::join!(host.stop(&new.id), message);

    assert_eq!(number?, 11);
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    let end = [taken(6), text("ok"), Event::Waiting, Event::Stopped];
    assert_eq!(events[6..11], [&end[..], &[said("say two")]].concat());
    let known = computer.known(&computer.first_thread()?)?;
    assert_eq!(known, ["say one", "think", "say two"]);
    Ok(())
}

/// It stops because it has failed before its first answer, and then it goes on by itself.
#[tokio::test]
async fn the_last_words_of_an_agent_count_for_the_next_one() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "fail and go on");
    host.start(new.clone()).await?;
    until_event(&host, &new.id, &failed("and go on")).await?;

    say(&host, &new.id, "say two").await?;

    until(&host, &new.id, SessionState::Finished, true).await?;
    let thread = computer.first_thread()?;
    assert_eq!(computer.known(&thread)?, ["fail and go on", "say two"]);
    assert_eq!(computer.opened()?, [opened(None), opened(Some(&thread))]);
    Ok(())
}

#[tokio::test]
async fn stopping_a_session_without_an_agent_does_nothing() -> TestResult {
    let (computer, host, new) = answered().await?;
    host.stop(&new.id).await;
    let events = events_until(&host, &new.id, SessionState::Finished, false).await?;

    host.stop(&new.id).await;
    host.stop(&computer.session("unknown", "").id).await;

    let after = events_until(&host, &new.id, SessionState::Finished, false).await?;
    assert_eq!(after, events);
    Ok(())
}
