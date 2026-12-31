//! An agent that has never answered in a session begins a conversation of its own again.

use evomix_host::{Event, SessionState};

use crate::TestResult;
use crate::stand_in::programs;
use crate::support::{Computer, events_until, failed, opened, say, send, taken, until};

#[tokio::test]
async fn an_agent_that_never_answered_starts_fresh_with_every_message() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "fail out of credit");
    host.start(new.clone()).await?;
    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
    let end = [
        taken(1),
        failed("out of credit"),
        Event::Waiting,
        Event::Stopped,
    ];
    assert_eq!(events[2..], end);

    say(&host, &new.id, "say hi").await?;

    until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(computer.opened()?, [opened(None), opened(None)]);
    let thread = format!("thread-{}", computer.starts()?[1].0);
    assert_eq!(computer.known(&thread)?, ["fail out of credit\n\nsay hi"]);
    Ok(())
}

#[tokio::test]
async fn three_messages_while_the_program_is_missing_arrive_together() -> TestResult {
    let computer = Computer::new(&[])?;
    let empty = computer.data();
    computer.change_shell(&empty, &[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "one");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Failed, false).await?;
    say(&host, &new.id, "two").await?;
    until(&host, &new.id, SessionState::Failed, false).await?;

    // The installation has changed the profile. Nobody has to tell EvoMix.
    computer.change_shell(&programs(), &[])?;
    say(&host, &new.id, "three").await?;

    until(&host, &new.id, SessionState::Finished, true).await?;
    let known = computer.known(&computer.first_thread()?)?;
    assert_eq!(known, ["one\n\ntwo\n\nthree"]);
    Ok(())
}

#[tokio::test]
async fn sending_again_after_a_failed_sign_in_works() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "sign out");
    host.start(new.clone()).await?;
    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
    let reason = "Codex could not sign in.\n\
        Run \"codex login\" in a terminal, or check the key of your provider. \
        Then send the message again.\nthe token has expired";
    assert_eq!(
        events[3..],
        [failed(reason), Event::Waiting, Event::Stopped]
    );

    send(&host, &new.id, "again", "sign out").await??;

    until(&host, &new.id, SessionState::Finished, true).await?;
    let thread = format!("thread-{}", computer.starts()?[1].0);
    assert_eq!(computer.known(&thread)?, ["sign out"]);
    Ok(())
}

/// The hook would block it again, together with everything that goes into the same text.
#[tokio::test]
async fn a_message_that_a_hook_has_blocked_stays_out_of_the_next_conversation() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "be silent");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    say(&host, &new.id, "a secret").await?;
    until(&host, &new.id, SessionState::Failed, true).await?;
    host.stop(&new.id).await;

    say(&host, &new.id, "say hi").await?;

    until(&host, &new.id, SessionState::Finished, true).await?;
    let thread = format!("thread-{}", computer.starts()?[1].0);
    assert_eq!(computer.known(&thread)?, ["be silent\n\nsay hi"]);
    Ok(())
}
