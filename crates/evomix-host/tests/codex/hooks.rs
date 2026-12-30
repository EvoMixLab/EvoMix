//! Messages that a hook in the person's settings of Codex keeps from it.

use evomix_host::Event;
use serde_json::json;

use crate::TestResult;
use crate::thread::{
    DROPPED, accept, end_turn, fail_turn, failed, first_message, hook, note, notify, ready,
    start_turn,
};

/// `said` is what the hook gives as its reason.
fn blocked(through: u64, said: &str) -> Event {
    let blocked = "A hook in your Codex settings has blocked the message.\n\
        Change the message or the hook.";
    let reason = format!("{blocked}{said}");
    Event::Blocked { through, reason }
}

/// Codex skips such a message, and the hook would block it again after a new start.
#[test]
fn a_message_that_a_hook_blocks_does_not_come_back() -> TestResult {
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

#[test]
fn codex_goes_on_with_the_message_after_a_blocked_one() -> TestResult {
    let mut talk = ready()?;
    first_message(&mut talk);
    for (request, message) in [(4, "two"), (5, "three"), (6, "four")] {
        talk.send(message);
        accept(&mut talk, request, "turn-1");
    }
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

#[test]
fn a_blocked_message_that_was_accepted_late_does_not_come_back() -> TestResult {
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

        let run = json!({"eventName": event, "status": status, "entries": entries});
        let params = json!({"threadId": "mine", "turnId": turn, "run": run});
        notify(&mut talk, "hook/completed", params);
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
