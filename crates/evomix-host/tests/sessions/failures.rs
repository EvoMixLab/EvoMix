//! What goes wrong after a message is stored becomes a part of the conversation.

use std::fs;

use std::path::Path;
use std::time::{Duration, Instant};

use evomix_host::{AgentKind, Event, NewSession, SendError, SessionState};
use tokio::time::sleep;

use crate::TestResult;
use crate::stand_in::programs;
use crate::support::{
    Computer, events_until, failed, in_time, run_sql, said, say, send, text, until,
};

#[tokio::test]
async fn what_keeps_an_agent_from_starting_is_in_the_conversation() -> TestResult {
    let codex = programs().join("codex").display().to_string();
    let install = "Install Codex 0.160.0 or later. Then send the message again.";
    for (case, expected) in [
        ("missing", format!("Codex is not installed.\n{install}")),
        ("0.150.0", format!("Codex 0.150.0 is too old.\n{install}")),
        (
            "broken",
            format!("Codex does not start.\n{codex}: it printed \"codex-cli broken\""),
        ),
        (
            "no shell",
            "EvoMix cannot read the settings of your shell, so it cannot find Codex.\n\
             No such file or directory (os error 2)"
                .to_owned(),
        ),
    ] {
        let computer = Computer::new(&[("STAND_IN_VERSION", case)])?;
        let host = computer.trusting_host().await?;
        match case {
            "missing" => computer.change_shell(&computer.data(), &[])?,
            "no shell" => fs::remove_file(computer.shell())?,
            _ => {}
        }
        let new = computer.session("s", "say hi");

        host.start(new.clone()).await?;

        let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
        let expected = [said("say hi"), failed(&expected), Event::Waiting];
        assert_eq!(events, expected, "{case}");
    }
    Ok(())
}

#[tokio::test]
async fn claude_code_that_is_not_installed_is_in_the_conversation() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = NewSession {
        agent: AgentKind::ClaudeCode,
        ..computer.session("s", "say hi")
    };

    host.start(new.clone()).await?;

    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
    let reason = "Claude Code is not installed.\n\
        Install Claude Code 2.1.335 or later. Then send the message again.";
    assert_eq!(events, [said("say hi"), failed(reason), Event::Waiting]);
    Ok(())
}

#[tokio::test]
async fn a_folder_that_is_gone_since_the_first_message_is_in_the_conversation() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say hi");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    host.stop(&new.id).await;
    fs::remove_dir(computer.project())?;

    say(&host, &new.id, "say ho").await?;

    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
    let reason = "EvoMix cannot open \"web-shop\".\nNo such file or directory (os error 2)";
    let expected = [said("say ho"), failed(reason), Event::Waiting];
    assert_eq!(events[6..], expected);
    Ok(())
}

#[tokio::test]
async fn a_database_that_cannot_be_written_stops_the_agent() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say one");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    let full = "CREATE TRIGGER full BEFORE INSERT ON event \
                WHEN NEW.body = '{\"type\":\"text\",\"data\":\"unstored\"}' \
                BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";
    run_sql(&computer, full).await?;

    let mut last = say(&host, &new.id, "say unstored").await?;
    until(&host, &new.id, SessionState::Failed, false).await?;

    computer.assert_nothing_runs()?;
    let failure = loop {
        match in_time(host.events_after(&new.id, last)).await? {
            Ok(events) => last = events.last().ok_or("it returned nothing")?.number,
            Err(failure) => break failure,
        }
    };
    assert!(
        failure.to_string().ends_with("the disk is full"),
        "{failure}"
    );
    Ok(())
}

/// Makes the database refuse every message.
const NO_MESSAGES: &str = "CREATE TRIGGER full BEFORE INSERT ON event WHEN NEW.message_id NOT NULL \
                           BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";

fn assert_is_full(result: Result<u64, SendError>) {
    let Err(SendError::Store(failure)) = &result else {
        panic!("{result:?}");
    };
    assert!(
        failure.to_string().ends_with("the disk is full"),
        "{failure}"
    );
}

#[tokio::test]
async fn a_message_that_cannot_be_stored_changes_nothing_without_an_agent() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say one");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    host.stop(&new.id).await;
    let list = host.sessions_after(0).await.sessions;
    run_sql(&computer, NO_MESSAGES).await?;

    assert_is_full(send(&host, &new.id, "2", "say two").await?);

    assert_eq!(host.sessions_after(0).await.sessions, list);
    run_sql(&computer, "DROP TRIGGER full").await?;
    assert_eq!(send(&host, &new.id, "2", "say two").await??, 7);
    until(&host, &new.id, SessionState::Finished, true).await?;
    let known = computer.known(&computer.first_thread()?)?;
    assert_eq!(known, ["say one", "say two"]);
    Ok(())
}

#[tokio::test]
async fn a_message_that_cannot_be_stored_ends_the_search_for_the_agent() -> TestResult {
    let computer = Computer::new(&[])?;
    let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/host/programs/hanging-shell");
    let host = computer.host_with(&shell).await?;
    host.trust(&computer.project()).await?;
    let new = computer.session("s", "say one");
    host.start(new.clone()).await?;
    run_sql(&computer, NO_MESSAGES).await?;
    let begin = Instant::now();

    assert_is_full(send(&host, &new.id, "2", "say two").await?);

    until(&host, &new.id, SessionState::Failed, false).await?;
    assert!(
        begin.elapsed() < Duration::from_secs(5),
        "it waited for the shell"
    );
    Ok(())
}

#[tokio::test]
async fn the_next_message_tells_what_could_not_be_stored() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "wait");
    // The answer of the stand-in.
    let full = "CREATE TRIGGER full BEFORE INSERT ON event WHEN NEW.body LIKE '%\"ok\"%' \
                BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";
    run_sql(&computer, full).await?;
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Failed, false).await?;
    run_sql(&computer, "DROP TRIGGER full").await?;

    say(&host, &new.id, "say two").await?;

    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    let mut turns = events.split(|event| *event == said("say two"));
    let Some([.., Event::Failed(reason), Event::Waiting, Event::Stopped]) = turns.next() else {
        return Err(format!("{events:?}").into());
    };
    let [what, warning, cause] = reason.lines().collect::<Vec<_>>()[..] else {
        return Err(reason.clone().into());
    };
    assert_eq!(
        what,
        "EvoMix could not save what Codex did, so it stopped Codex."
    );
    assert_eq!(warning, "Codex may have done a part of the work.");
    assert!(cause.ends_with("the disk is full"), "{cause}");
    assert_eq!(events[events.len() - 2..], [text("ok"), Event::Waiting]);
    Ok(())
}

#[tokio::test]
async fn closing_takes_no_longer_with_many_agents() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    for id in ["1", "2", "3", "4", "5", "6", "7", "8"] {
        // Each needs a second to go.
        let new = computer.session(id, "linger");
        host.start(new.clone()).await?;
        until(&host, &new.id, SessionState::Finished, true).await?;
    }
    let begin = Instant::now();

    in_time(host.close()).await?;

    assert!(
        begin.elapsed() < Duration::from_secs(5),
        "one after the other"
    );
    computer.assert_nothing_runs()
}

#[tokio::test]
async fn closing_stops_every_agent() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let sessions = ["1", "2", "3"].map(|id| computer.session(id, "wait"));
    for new in &sessions {
        host.start(new.clone()).await?;
    }
    in_time(async {
        while computer.starts()?.len() < sessions.len() {
            sleep(Duration::from_millis(10)).await;
        }
        TestResult::Ok(())
    })
    .await??;

    in_time(host.close()).await?;

    computer.assert_nothing_runs()?;
    let late = computer.session("late", "say hi");
    assert!(host.start(late).await.is_err());
    let host = computer.host().await?;
    for new in &sessions {
        let events = events_until(&host, &new.id, SessionState::Stopped, false).await?;
        assert_eq!(events.last(), Some(&Event::Stopped));
    }
    assert_eq!(host.sessions_after(0).await.sessions.len(), 3);
    Ok(())
}
