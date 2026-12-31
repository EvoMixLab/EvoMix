//! Messages that a hook in the person's settings of Codex keeps from it.

use evomix_host::Event;
use serde_json::json;

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{
    DROPPED, accept, end_turn, fail_turn, failed, first_message, hook, hooks, note, notify, ready,
    start_turn,
};

/// `said` is what the hook gives as its reason.
fn blocked(through: u64, said: &str) -> Event {
    let blocked = "A hook in your Codex settings has blocked the message.\n\
        Change the message or the hook.";
    Event::Blocked {
        first: through,
        through,
        reason: format!("{blocked}{said}"),
    }
}

/// Codex goes on with a turn that has several messages.
fn talk_with(messages: &[&str]) -> TestResult<Talk> {
    let mut talk = ready()?;
    first_message(&mut talk);
    for (request, message) in (4..).zip(messages) {
        talk.send(message);
        accept(&mut talk, request, "turn-1");
    }
    Ok(talk)
}

#[test]
fn a_message_that_a_hook_blocks_is_reported_with_the_reason() -> TestResult {
    let warning = json!({"kind": "warning", "text": "it took long"});
    let feedback = json!({"kind": "feedback", "text": "it has a password"});
    let stop = json!({"kind": "stop", "text": "not today"});
    for (status, entries, said) in [
        ("blocked", json!([warning, feedback]), "\nit has a password"),
        ("stopped", json!([stop]), "\nnot today"),
        ("stopped", json!([]), ""),
    ] {
        let mut talk = ready()?;
        talk.send("one");
        accept(&mut talk, 3, "turn-1");
        start_turn(&mut talk, "turn-1");

        hook(&mut talk, "turn-1", status, &entries);
        assert_eq!(talk.take_events(), []);
        end_turn(&mut talk, "turn-1");

        assert_eq!(talk.take_events(), [blocked(1, said), Event::Waiting]);
        assert_eq!((talk.taken, talk.start_again), (0, false), "{status}");
    }
    Ok(())
}

/// The hook has looked at them together, so nobody knows which of them it does not like.
#[test]
fn messages_in_one_text_are_blocked_together() -> TestResult {
    let mut talk = ready()?;
    talk.send_together(&["one", "two"]);
    accept(&mut talk, 3, "turn-1");
    start_turn(&mut talk, "turn-1");

    let entries = json!([{"kind": "feedback", "text": "it has a password"}]);
    hook(&mut talk, "turn-1", "blocked", &entries);
    end_turn(&mut talk, "turn-1");

    let reason = "A hook in your Codex settings has blocked several messages.\n\
        Codex got them as one text. Send them one by one, or change the hook.\n\
        it has a password";
    let blocked = Event::Blocked {
        first: 1,
        through: 2,
        reason: reason.to_owned(),
    };
    assert_eq!(talk.take_events(), [blocked, Event::Waiting]);
    Ok(())
}

#[test]
fn codex_goes_on_with_the_message_after_a_blocked_one() -> TestResult {
    let mut talk = talk_with(&["two", "three", "four"])?;
    let entries = json!([{"kind": "feedback", "text": "it has a password"}]);

    hook(&mut talk, "turn-1", "blocked", &entries);
    hook(&mut talk, "turn-1", "completed", &json!([]));
    note(&mut talk, 3, "turn-1");
    assert_eq!(talk.take_events(), [blocked(2, "\nit has a password")]);
    assert_eq!((talk.taken, talk.start_again), (3, false));

    // The hook has nothing to do with the last one.
    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [failed(DROPPED), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (3, true));
    Ok(())
}

/// The turn can fail before the hook has seen the next message.
#[test]
fn a_message_after_a_blocked_one_is_not_blocked_with_it() -> TestResult {
    let mut talk = ready()?;
    for (request, message) in [(3, "one"), (4, "two")] {
        talk.send(message);
        accept(&mut talk, request, "turn-1");
    }
    start_turn(&mut talk, "turn-1");
    hook(&mut talk, "turn-1", "stopped", &json!([]));

    fail_turn(&mut talk, "turn-1", &json!({"message": "the disk is full"}));

    let expected = [blocked(1, ""), failed("the disk is full"), Event::Waiting];
    assert_eq!(talk.take_events(), expected);
    assert_eq!((talk.taken, talk.start_again), (0, true));
    Ok(())
}

#[test]
fn several_hooks_look_at_one_message_after_the_other() -> TestResult {
    let mut talk = talk_with(&["two", "three", "four"])?;
    let nothing = json!([]);
    let feedback = json!([{"kind": "feedback", "text": "it has a password"}]);
    let stop = json!([{"kind": "stop", "text": "not today"}]);

    let both = [("stopped", &stop), ("blocked", &feedback)];
    hooks(&mut talk, "turn-1", &both);
    let neither = [("completed", &nothing), ("completed", &nothing)];
    hooks(&mut talk, "turn-1", &neither);
    note(&mut talk, 3, "turn-1");
    let second = [("completed", &nothing), ("blocked", &feedback)];
    hooks(&mut talk, "turn-1", &second);
    end_turn(&mut talk, "turn-1");

    let four = blocked(4, "\nit has a password");
    let expected = [blocked(2, "\nnot today"), four, Event::Waiting];
    assert_eq!(talk.take_events(), expected);
    assert_eq!((talk.taken, talk.start_again), (3, false));
    Ok(())
}

/// That happens when it cannot write its files.
#[test]
fn a_hook_without_a_reason_hides_no_other_reason() -> TestResult {
    let nothing = json!([]);
    let feedback = json!([{"kind": "feedback", "text": "it has a password"}]);
    let (silent, speaking) = (("stopped", &nothing), ("blocked", &feedback));
    for both in [[silent, speaking], [speaking, silent]] {
        let mut talk = talk_with(&["two"])?;
        hooks(&mut talk, "turn-1", &both);
        end_turn(&mut talk, "turn-1");

        let expected = [blocked(2, "\nit has a password"), Event::Waiting];
        assert_eq!(talk.take_events(), expected);
    }
    Ok(())
}

#[test]
fn a_message_that_codex_loses_before_a_blocked_one_was_not_blocked() -> TestResult {
    // The blocked one does not have to be from here.
    for messages in [&["two", "three"][..], &["two"]] {
        let mut talk = talk_with(messages)?;

        hook(&mut talk, "turn-1", "completed", &json!([]));
        hook(&mut talk, "turn-1", "stopped", &json!([]));
        end_turn(&mut talk, "turn-1");

        let expected = [failed(DROPPED), Event::Waiting];
        assert_eq!(talk.take_events(), expected, "{messages:?}");
        assert_eq!((talk.taken, talk.start_again), (1, true), "{messages:?}");
    }
    Ok(())
}

/// Codex can begin a turn while it still finishes the one before.
#[test]
fn a_hook_looks_at_the_next_message_of_its_own_turn() -> TestResult {
    let mut talk = ready()?;
    for (number, turn) in [(1, "turn-1"), (2, "turn-2"), (3, "turn-2")] {
        talk.send("go on");
        accept(&mut talk, number + 2, turn);
    }
    start_turn(&mut talk, "turn-1");
    start_turn(&mut talk, "turn-2");
    note(&mut talk, 2, "turn-2");

    hook(&mut talk, "turn-2", "stopped", &json!([]));
    note(&mut talk, 1, "turn-1");
    end_turn(&mut talk, "turn-1");
    end_turn(&mut talk, "turn-2");

    assert_eq!(talk.take_events(), [blocked(3, ""), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}

#[test]
fn a_blocked_message_that_was_accepted_late_is_reported() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    start_turn(&mut talk, "turn-1");

    hook(&mut talk, "turn-1", "stopped", &json!([]));
    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), []);
    accept(&mut talk, 3, "turn-1");

    assert_eq!(talk.take_events(), [blocked(1, ""), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (0, false));
    Ok(())
}

#[test]
fn a_blocked_message_and_the_error_of_its_turn_are_both_reported() -> TestResult {
    let mut talk = ready()?;
    first_message(&mut talk);
    talk.send("two");
    accept(&mut talk, 4, "turn-1");
    hook(&mut talk, "turn-1", "stopped", &json!([]));

    let error = json!({"message": "the model is gone"});
    fail_turn(&mut talk, "turn-1", &error);

    let expected = [blocked(2, ""), failed("the model is gone"), Event::Waiting];
    assert_eq!(talk.take_events(), expected);
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

#[test]
fn a_hook_explains_only_what_it_has_blocked() -> TestResult {
    let entries = json!([{"kind": "context", "text": "the weather is fine"}]);
    for (turn, event, status) in [
        ("turn-1", "userPromptSubmit", "completed"),
        ("turn-1", "userPromptSubmit", "failed"),
        ("turn-1", "preToolUse", "blocked"),
        ("turn-0", "userPromptSubmit", "blocked"),
    ] {
        let mut talk = ready()?;
        talk.send("one");
        accept(&mut talk, 3, "turn-1");
        start_turn(&mut talk, "turn-1");

        for (method, status) in [("hook/started", "running"), ("hook/completed", status)] {
            let run = json!({"eventName": event, "status": status, "entries": entries});
            let params = json!({"threadId": "mine", "turnId": turn, "run": run});
            notify(&mut talk, method, params);
        }
        end_turn(&mut talk, "turn-1");

        let case = format!("{turn} {event} {status}");
        let expected = [failed(DROPPED), Event::Waiting];
        assert_eq!(talk.take_events(), expected, "{case}");
        assert_eq!((talk.taken, talk.start_again), (0, true), "{case}");
    }
    Ok(())
}

/// Codex may name no turn for a hook that belongs to the whole session.
#[test]
fn a_hook_without_a_turn_changes_nothing() -> TestResult {
    let mut talk = ready()?;
    let run = json!({"eventName": "sessionStart", "status": "stopped", "entries": []});

    let params = json!({"threadId": "mine", "turnId": null, "run": run});
    notify(&mut talk, "hook/completed", params);

    assert_eq!(talk.take_events(), []);
    Ok(())
}
