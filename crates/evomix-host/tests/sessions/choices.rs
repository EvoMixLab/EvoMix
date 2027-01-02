//! What a person chooses for a session counts from the next message on, and never for another one.

use std::fs;
use std::time::Duration;

use evomix_host::{
    AgentKind, Choices, ChooseError, Event, Host, Mode, NewSession, SendError, SessionId,
    SessionState, SessionSummary, StartError, UsedMode, Uses,
};
use evomix_protocol::Answer;
use serde_json::json;
use tokio::time::sleep;

use crate::TestResult;
use crate::support::{
    Computer, Values, events_until, in_time, run_sql, said, say, send, taken, text, until,
    until_event,
};

fn choices(mode: Mode, model: &str, effort: &str) -> Choices {
    Choices {
        mode: Some(mode),
        model: Some(model.to_owned()),
        effort: Some(effort.to_owned()),
    }
}

/// What Codex tells when it works with these.
fn uses(mode: Mode, model: &str, effort: &str) -> Uses {
    Uses {
        mode: Some(UsedMode::Known(mode)),
        model: Some(model.to_owned()),
        effort: Some(effort.to_owned()),
    }
}

fn value(start: usize, model: &str, effort: &str) -> Values {
    (start, Some(model.to_owned()), Some(effort.to_owned()))
}

/// A session in which Codex has answered this, and waits.
async fn answered(first: &str, choices: Choices) -> TestResult<(Computer, Host, SessionId)> {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = NewSession {
        choices,
        ..computer.session("s", first)
    };
    let id = new.id.clone();
    host.start(new).await?;
    until(&host, &id, SessionState::Finished, true).await?;
    Ok((computer, host, id))
}

async fn choose(
    host: &Host,
    session: &SessionId,
    choices: &Choices,
) -> TestResult<Result<(), ChooseError>> {
    in_time(host.choose(session, choices.clone())).await
}

/// Sends a message, and waits until it is answered.
async fn ask(host: &Host, session: &SessionId, text: &str) -> TestResult {
    say(host, session, text).await?;
    until(host, session, SessionState::Finished, true).await
}

/// The only session in the list.
async fn summary(host: &Host) -> TestResult<SessionSummary> {
    let sessions = host.sessions_after(0).await;
    Ok(sessions.into_iter().next().ok_or("there is none")?)
}

#[tokio::test]
async fn what_was_chosen_lasts() -> TestResult {
    let (computer, host, id) = answered("say one", Choices::default()).await?;
    assert_eq!(computer.values()?, [(0, None, None)]);
    let chosen = choices(Mode::FullAccess, "gpt-large", "high");
    choose(&host, &id, &chosen).await??;
    host.close().await;

    let host = computer.host().await?;
    let listed = summary(&host).await?;
    assert_eq!((listed.choices, listed.uses), (chosen, Uses::default()));
    assert!(!listed.choice_waits, "nothing works with other ones");
    ask(&host, &id, "say two").await?;

    let modes = [
        json!([null, null, null]),
        json!(["never", "danger-full-access", "user"]),
    ];
    assert_eq!(computer.modes()?, modes);
    assert_eq!(computer.values()?[1], value(1, "gpt-large", "high"));
    Ok(())
}

/// Codex takes another mode only when it opens a conversation.
#[tokio::test]
async fn the_old_program_gets_no_message_after_a_choice() -> TestResult {
    let before = choices(Mode::Auto, "gpt-small", "low");
    let (computer, host, id) = answered("say one", before).await?;
    let chosen = choices(Mode::ReadOnly, "gpt-large", "high");

    choose(&host, &id, &chosen).await??;

    let listed = summary(&host).await?;
    assert_eq!(listed.choices, chosen);
    assert_eq!(listed.uses, uses(Mode::Auto, "gpt-small", "low"));
    assert!(listed.choice_waits && listed.running);
    assert_eq!(computer.starts()?.len(), 1, "it waits for the message");

    say(&host, &id, "say two").await?;

    let events = events_until(&host, &id, SessionState::Finished, true).await?;
    let thread = computer.first_thread()?;
    let ready = Event::Ready {
        session: thread.clone(),
    };
    let expected = [
        said("say one"),
        ready.clone(),
        taken(1),
        text("one"),
        Event::Waiting,
        Event::Stopped,
        said("say two"),
        ready,
        taken(7),
        text("two"),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    let values = [value(0, "gpt-small", "low"), value(1, "gpt-large", "high")];
    assert_eq!(computer.values()?, values);
    assert_eq!(computer.starts()?.len(), 2);
    assert_eq!(computer.known(&thread)?, ["say one", "say two"]);
    let mode = json!(["on-request", "read-only", "user"]);
    assert_eq!(computer.modes()?.last(), Some(&mode));
    let listed = summary(&host).await?;
    assert_eq!(listed.uses, uses(Mode::ReadOnly, "gpt-large", "high"));
    assert!(!listed.choice_waits);
    Ok(())
}

#[tokio::test]
async fn nothing_starts_again_for_a_choice_that_was_taken_back() -> TestResult {
    let before = choices(Mode::Auto, "gpt-small", "low");
    let (computer, host, id) = answered("say one", before.clone()).await?;

    choose(&host, &id, &choices(Mode::FullAccess, "gpt-large", "low")).await??;
    assert!(summary(&host).await?.choice_waits);
    choose(&host, &id, &before).await??;
    assert!(!summary(&host).await?.choice_waits);
    ask(&host, &id, "say two").await?;

    assert_eq!(computer.values()?, vec![value(0, "gpt-small", "low"); 2]);
    Ok(())
}

#[tokio::test]
async fn codex_takes_a_model_and_an_effort_without_a_new_start() -> TestResult {
    let (computer, host, id) = answered("say one", choices(Mode::Auto, "gpt-small", "low")).await?;

    choose(&host, &id, &choices(Mode::Auto, "gpt-large", "high")).await??;
    let listed = summary(&host).await?;
    assert_eq!(listed.uses, uses(Mode::Auto, "gpt-small", "low"));
    assert!(listed.choice_waits);
    ask(&host, &id, "say two").await?;

    let values = [value(0, "gpt-small", "low"), value(0, "gpt-large", "high")];
    assert_eq!(computer.values()?, values);
    let listed = summary(&host).await?;
    assert_eq!(listed.uses, uses(Mode::Auto, "gpt-large", "high"));
    assert!(!listed.choice_waits);
    Ok(())
}

#[tokio::test]
async fn nobody_can_choose_while_an_answer_runs() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "wait");
    let before = new.choices.clone();
    host.start(new.clone()).await?;
    let chosen = choices(Mode::Auto, "gpt-large", "high");

    let starting = choose(&host, &new.id, &chosen).await?;
    assert!(matches!(starting, Err(ChooseError::AtWork)), "{starting:?}");
    until_event(&host, &new.id, &taken(1)).await?;
    let working = choose(&host, &new.id, &chosen).await?;
    assert!(matches!(working, Err(ChooseError::AtWork)), "{working:?}");
    assert_eq!(summary(&host).await?.choices, before);

    host.stop(&new.id).await;
    choose(&host, &new.id, &chosen).await??;
    let listed = summary(&host).await?;
    assert_eq!(listed.choices, chosen);
    assert!(listed.choice_waits, "no agent runs");
    say(&host, &new.id, "say two").await?;
    until_event(&host, &new.id, &text("two")).await?;
    assert!(!summary(&host).await?.choice_waits);
    Ok(())
}

/// Nobody can choose any more then. Until then, choosing the same again changes nothing.
async fn until_at_work(host: &Host, session: &SessionId, choices: &Choices) -> TestResult {
    in_time(async {
        while !matches!(
            host.choose(session, choices.clone()).await,
            Err(ChooseError::AtWork)
        ) {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
}

/// It can do so between a choice and the message, and think for a long time before it says anything. The
/// old values would count for the message then, also for those that Codex takes with a text.
#[tokio::test]
async fn an_agent_that_goes_on_by_itself_gets_no_message_after_a_choice() -> TestResult {
    let speaks = ("go on when told", SessionState::Stopped);
    // The list keeps the state from before, because nothing was said since.
    let thinks = ("think when told", SessionState::Finished);
    for ((first, stopped), mode, model) in [
        (speaks, Mode::ReadOnly, "gpt-small"),
        (speaks, Mode::Auto, "gpt-large"),
        (thinks, Mode::ReadOnly, "gpt-small"),
        (thinks, Mode::Auto, "gpt-large"),
    ] {
        let (computer, host, id) = answered(first, choices(Mode::Auto, "gpt-small", "low")).await?;
        let other = choices(mode, model, "low");
        choose(&host, &id, &other).await??;
        fs::write(computer.codex_home().join("go-on"), "")?;
        until_at_work(&host, &id, &other).await?;

        let refused = send(&host, &id, "two", "say two").await?;

        assert!(matches!(refused, Err(SendError::AtWork)), "{refused:?}");
        host.stop(&id).await;
        let events = events_until(&host, &id, stopped, false).await?;
        assert!(!events.contains(&said("say two")), "{events:?}");
        send(&host, &id, "two", "say two").await??;
        until(&host, &id, SessionState::Finished, true).await?;
        assert_eq!(computer.values()?.last(), Some(&value(1, model, "low")));
    }
    Ok(())
}

/// Waits until the agent has asked so many questions, and returns their numbers.
async fn until_asked(host: &Host, count: usize) -> TestResult<Vec<u64>> {
    in_time(async {
        let mut revision = 0;
        loop {
            for summary in host.sessions_after(revision).await {
                revision = revision.max(summary.revision);
                if summary.requests.len() == count {
                    return summary.requests;
                }
            }
        }
    })
    .await
}

/// The reason is a message that waits, too, and Codex works on with the old values until it gets that.
#[tokio::test]
async fn a_choice_waits_as_long_as_the_reason_for_a_refusal() -> TestResult {
    let before = uses(Mode::Auto, "gpt-small", "low");
    for (mode, model, then) in [
        (Mode::Auto, "gpt-large", (SessionState::Finished, true)),
        (Mode::ReadOnly, "gpt-small", (SessionState::Failed, false)),
    ] {
        let first = choices(Mode::Auto, "gpt-small", "low");
        let (computer, host, id) = answered("wonder when told", first).await?;
        choose(&host, &id, &choices(mode, model, "low")).await??;
        fs::write(computer.codex_home().join("go-on"), "")?;
        let asked = until_asked(&host, 2).await?;
        let refusal = |reason: Option<&str>| Answer::Refuse {
            reason: reason.map(ToOwned::to_owned),
            goes_on: true,
        };

        in_time(host.answer(&id, asked[0], refusal(Some("say two")))).await??;

        let listed = summary(&host).await?;
        assert_eq!((&listed.uses, listed.choice_waits), (&before, true));
        in_time(host.answer(&id, asked[1], refusal(None))).await??;
        until(&host, &id, then.0, then.1).await?;
        if mode == Mode::ReadOnly {
            let listed = summary(&host).await?;
            assert_eq!((&listed.uses, listed.choice_waits), (&before, true));
            ask(&host, &id, "say three").await?;
        }
        let listed = summary(&host).await?;
        assert_eq!(listed.uses, uses(mode, model, "low"));
        assert!(!listed.choice_waits);
        let known = computer.known(&computer.first_thread()?)?;
        assert!(known.last().is_some_and(|text| text.starts_with("say two")));
    }
    Ok(())
}

/// Otherwise the list would show old values as the ones that the agent works with in place of the chosen.
#[tokio::test]
async fn what_the_agent_works_with_is_unknown_until_it_tells_it_again() -> TestResult {
    let before = choices(Mode::Auto, "gpt-small", "low");
    let (_computer, host, id) = answered("say one", before.clone()).await?;
    choose(&host, &id, &choices(Mode::Auto, "gpt-large", "low")).await??;
    say(&host, &id, "refuse").await?;
    until(&host, &id, SessionState::Failed, false).await?;
    assert_eq!(summary(&host).await?.uses, Uses::default());

    let (computer, host, id) = answered("say one", before).await?;
    host.stop(&id).await;
    let thread = computer
        .codex_home()
        .join("threads")
        .join(computer.first_thread()?);
    fs::remove_file(thread)?;
    say(&host, &id, "say two").await?;
    until(&host, &id, SessionState::Failed, false).await?;
    assert_eq!(summary(&host).await?.uses, Uses::default());
    Ok(())
}

/// Codex tells what it works with, so the same values are no change.
#[tokio::test]
async fn what_the_agent_works_with_already_does_not_wait() -> TestResult {
    let (computer, host, id) = answered("say one", Choices::default()).await?;
    let told = uses(Mode::ReadOnly, "gpt-default", "medium");
    assert_eq!(summary(&host).await?.uses, told);

    choose(
        &host,
        &id,
        &choices(Mode::ReadOnly, "gpt-default", "medium"),
    )
    .await??;

    assert!(!summary(&host).await?.choice_waits);
    ask(&host, &id, "say two").await?;
    assert_eq!(computer.values()?[1], value(0, "gpt-default", "medium"));
    Ok(())
}

#[tokio::test]
async fn a_mode_that_the_agent_changes_itself_starts_nothing_again() -> TestResult {
    let chosen = choices(Mode::Auto, "gpt-small", "low");
    let first = "become never dangerFullAccess";
    let (computer, host, id) = answered(first, chosen.clone()).await?;
    let listed = summary(&host).await?;
    assert_eq!(listed.uses, uses(Mode::FullAccess, "gpt-small", "low"));
    assert!(!listed.choice_waits);

    ask(&host, &id, "say two").await?;
    assert_eq!(computer.starts()?.len(), 1);

    // What was chosen is still the same, but the agent does not work with it.
    choose(&host, &id, &chosen).await??;
    assert!(summary(&host).await?.choice_waits);
    ask(&host, &id, "say three").await?;
    assert_eq!(computer.values()?[2], value(1, "gpt-small", "low"));
    let listed = summary(&host).await?;
    assert_eq!(listed.uses, uses(Mode::Auto, "gpt-small", "low"));
    Ok(())
}

#[tokio::test]
async fn a_choice_that_cannot_be_stored_changes_nothing() -> TestResult {
    let before = choices(Mode::Auto, "gpt-small", "low");
    let other = choices(Mode::Auto, "gpt-large", "high");
    let (computer, host, id) = answered("say one", before).await?;
    let listed = summary(&host).await?;
    let full = "CREATE TRIGGER full BEFORE UPDATE OF effort ON session \
                BEGIN SELECT RAISE(FAIL, 'the disk is full'); END";
    run_sql(&computer, full).await?;

    for runs in [true, false] {
        if !runs {
            host.stop(&id).await;
        }
        let refused = choose(&host, &id, &other).await?;
        assert!(matches!(refused, Err(ChooseError::Store(_))), "{refused:?}");
        let now = summary(&host).await?;
        assert_eq!((&now.choices, &now.uses), (&listed.choices, &listed.uses));
        assert!(!now.choice_waits, "runs: {runs}");
    }

    run_sql(&computer, "DROP TRIGGER full").await?;
    ask(&host, &id, "say two").await?;
    choose(&host, &id, &other).await??;
    ask(&host, &id, "say three").await?;
    let values = computer.values()?;
    assert_eq!(values[1], value(1, "gpt-small", "low"));
    assert_eq!(values[2], value(1, "gpt-large", "high"));
    Ok(())
}

#[tokio::test]
async fn an_agent_has_only_its_own_modes() -> TestResult {
    let (_computer, host, id) =
        answered("say one", choices(Mode::Auto, "gpt-small", "low")).await?;
    let plan = choices(Mode::Plan, "gpt-small", "low");

    let refused = choose(&host, &id, &plan)
        .await?
        .err()
        .ok_or("it was taken")?;
    assert!(matches!(refused, ChooseError::NotOffered(_)), "{refused:?}");
    assert_eq!(refused.to_string(), "Codex has no mode plan");

    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    for (agent, choices, words) in [
        (AgentKind::Codex, plan, "Codex has no mode plan"),
        (
            AgentKind::ClaudeCode,
            Choices {
                effort: Some("huge".to_owned()),
                ..Choices::default()
            },
            "Claude Code has no effort huge",
        ),
    ] {
        let new = NewSession {
            agent,
            choices,
            ..computer.session("s", "say one")
        };
        let refused = host.start(new).await.err().ok_or("it has started")?;
        assert!(matches!(refused, StartError::NotOffered(_)), "{refused:?}");
        assert_eq!(refused.to_string(), words);
    }
    assert_eq!(host.sessions_after(0).await, []);
    Ok(())
}

/// Nobody could say what would count then.
#[tokio::test]
async fn a_value_can_only_be_replaced() -> TestResult {
    let chosen = choices(Mode::Auto, "gpt-small", "low");
    let (_computer, host, id) = answered("say one", chosen.clone()).await?;
    for lacks in [
        Choices {
            mode: None,
            ..chosen.clone()
        },
        Choices {
            model: None,
            ..chosen.clone()
        },
        Choices {
            effort: None,
            ..chosen.clone()
        },
    ] {
        let refused = choose(&host, &id, &lacks).await?;
        assert!(matches!(refused, Err(ChooseError::NoDefault)), "{lacks:?}");
    }
    assert_eq!(summary(&host).await?.choices, chosen);
    Ok(())
}
