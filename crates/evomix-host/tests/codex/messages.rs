//! When Codex has taken a message into its conversation, and when it has to be started again.

use evomix_host::{Codex, CodexSettings, Event};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{
    accept, end_turn, failed, item, note, notify, ready, refuse, start_turn, text,
};

/// Codex gets its first message, which is request 3, and begins a turn with it.
fn first_message(talk: &mut Talk) {
    talk.send("one");
    accept(talk, 3, "turn-1");
    start_turn(talk, "turn-1");
    note(talk, "turn-1");
}

fn say(talk: &mut Talk, message: &str, piece: &str) {
    let params = json!({"threadId": "mine", "itemId": message, "delta": piece});
    notify(talk, "item/agentMessage/delta", params);
}

const DROPPED: &str = "Codex did not take the message.\nSend the message again.";

#[test]
fn a_message_that_comes_when_a_turn_ends_gets_a_turn_of_its_own() -> TestResult {
    let mut talk = ready()?;
    first_message(&mut talk);
    talk.send("two");

    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [], "the second message is still open");

    accept(&mut talk, 4, "turn-2");
    start_turn(&mut talk, "turn-2");
    note(&mut talk, "turn-2");
    end_turn(&mut talk, "turn-2");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}

#[test]
fn a_turn_can_be_over_before_codex_has_accepted_its_message() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");

    start_turn(&mut talk, "turn-1");
    note(&mut talk, "turn-1");
    end_turn(&mut talk, "turn-1");
    accept(&mut talk, 3, "turn-1");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

#[test]
fn a_session_that_cannot_be_opened_never_gets_ready() -> TestResult {
    let start = "Codex cannot start a session.\nFix the cause, and then send the message again.";
    let resume =
        "Codex cannot go on with this session.\nSend the message again, or start a new session.";
    for (earlier, request, reason) in [
        (None, 1, start),
        (None, 2, start),
        (Some("earlier"), 1, resume),
        (Some("earlier"), 2, resume),
    ] {
        for messages in 0..3 {
            let mut talk = Talk::start(Codex::new(CodexSettings::default()), earlier, None);
            for _ in 0..messages {
                talk.send("too early");
            }

            if request == 2 {
                talk.receive(r#"{"id":1,"result":{}}"#);
            }
            refuse(&mut talk, request, "the disk is full");

            let reason = format!("{reason}\nthe disk is full");
            let case = format!("{earlier:?}, request {request}, {messages} messages");
            assert_eq!(
                talk.take_events(),
                [failed(&reason), Event::Waiting],
                "{case}"
            );
            assert_eq!((talk.taken, talk.start_again), (0, true), "{case}");
        }
    }
    Ok(())
}

#[test]
fn a_second_message_of_codex_begins_with_an_empty_line() -> TestResult {
    let mut talk = ready()?;

    say(&mut talk, "message-1", "One");
    say(&mut talk, "message-1", ".");
    say(&mut talk, "message-2", "Two");
    say(&mut talk, "message-2", ".");
    let whole = json!({"type": "agentMessage", "id": "message-3", "text": "Three."});
    item(&mut talk, "item/completed", whole);

    let expected = ["One", ".", "\n\nTwo", ".", "\n\nThree."].map(text);
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

/// Only a message that goes on with the last answer needs the empty line.
#[test]
fn what_ends_an_answer_makes_the_empty_line_unnecessary() -> TestResult {
    let search = |talk: &mut Talk, method: &str| {
        let call = json!({"type": "webSearch", "id": "call-1", "query": "rust"});
        item(talk, method, call);
    };
    let approval = r#"{"id":9,"method":"item/fileChange/requestApproval","params":{}}"#;
    type Between<'a> = &'a dyn Fn(&mut Talk);
    let cases: [(&str, Between, &str); 7] = [
        (
            "a tool has ended",
            &|talk| search(talk, "item/completed"),
            "\n\nTwo.",
        ),
        (
            "a tool has started",
            &|talk| search(talk, "item/started"),
            "Two.",
        ),
        (
            "something was declined",
            &|talk| talk.receive(approval),
            "Two.",
        ),
        (
            "the turn has ended",
            &|talk| end_turn(talk, "turn-1"),
            "Two.",
        ),
        ("a message was sent", &|talk| talk.send("two"), "\n\nTwo."),
        (
            "the turn has ended, but a message is open",
            &|talk| {
                talk.send("two");
                end_turn(talk, "turn-1");
            },
            "\n\nTwo.",
        ),
        (
            "Codex has taken a message",
            &|talk| {
                talk.send("two");
                note(talk, "turn-1");
            },
            "Two.",
        ),
    ];
    for (case, between, expected) in cases {
        let mut talk = ready()?;
        first_message(&mut talk);
        say(&mut talk, "message-1", "One.");

        between(&mut talk);
        talk.take_events();
        say(&mut talk, "message-2", "Two.");

        assert_eq!(talk.take_events(), [text(expected)], "{case}");
    }
    Ok(())
}

#[test]
fn nothing_counts_as_taken_after_a_refused_message() -> TestResult {
    for refused in [[4, 6], [6, 4]] {
        let mut talk = ready()?;
        first_message(&mut talk);
        for message in ["two", "three", "four"] {
            talk.send(message);
        }

        for request in refused {
            refuse(&mut talk, request, "it is compacting");
        }
        accept(&mut talk, 5, "turn-1");
        note(&mut talk, "turn-1");
        end_turn(&mut talk, "turn-1");

        let reason = "Codex refused the message.\nSend the message again.\nit is compacting";
        let expected = [failed(reason), failed(reason), Event::Waiting];
        assert_eq!(talk.take_events(), expected, "{refused:?}");
        assert_eq!((talk.taken, talk.start_again), (1, true), "{refused:?}");
    }
    Ok(())
}

#[test]
fn a_message_before_the_refused_one_still_counts() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    talk.send("two");
    accept(&mut talk, 3, "turn-1");
    start_turn(&mut talk, "turn-1");

    refuse(&mut talk, 4, "it is compacting");
    note(&mut talk, "turn-1");

    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}

#[test]
fn a_turn_that_ends_before_codex_has_noted_its_message_starts_codex_again() -> TestResult {
    let error = json!({"message": "the model is gone"});
    for (status, error, reason) in [
        ("completed", Value::Null, DROPPED),
        ("interrupted", Value::Null, DROPPED),
        ("failed", error, "the model is gone"),
    ] {
        let mut talk = ready()?;
        talk.send("one");
        accept(&mut talk, 3, "turn-1");
        start_turn(&mut talk, "turn-1");

        let turn = json!({"id": "turn-1", "status": status, "error": error});
        let params = json!({"threadId": "mine", "turn": turn});
        notify(&mut talk, "turn/completed", params);

        assert_eq!(
            talk.take_events(),
            [failed(reason), Event::Waiting],
            "{status}"
        );
        assert_eq!((talk.taken, talk.start_again), (0, true), "{status}");
    }
    Ok(())
}

#[test]
fn a_message_that_was_accepted_for_a_turn_that_is_over_is_lost() -> TestResult {
    let mut talk = ready()?;
    first_message(&mut talk);
    talk.send("two");
    end_turn(&mut talk, "turn-1");

    accept(&mut talk, 4, "turn-1");

    assert_eq!(talk.take_events(), [failed(DROPPED), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}

#[test]
fn an_answer_that_names_no_turn_is_reported() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");

    talk.receive(r#"{"id":3,"result":{}}"#);

    let reason = "EvoMix cannot read turn/start of Codex: missing field `turn`";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (0, true));
    Ok(())
}

#[test]
fn a_missing_sign_in_says_what_to_do() -> TestResult {
    let mut talk = ready()?;
    first_message(&mut talk);

    let error = json!({"message": "the token has expired", "codexErrorInfo": "unauthorized"});
    let turn = json!({"id": "turn-1", "status": "failed", "error": error});
    let params = json!({"threadId": "mine", "turn": turn});
    notify(&mut talk, "turn/completed", params);

    let reason = "Codex could not sign in.\n\
        Run \"codex login\" in a terminal, or check the key of your provider. \
        Then send the message again.\nthe token has expired";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}
