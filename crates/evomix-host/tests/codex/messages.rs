//! When Codex has taken a message into its conversation, and when it has to be started again.

use evomix_host::Part::{File, Picture, Text};
use evomix_host::{Codex, CodexSettings, Event};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{
    DROPPED, accept, end_turn, fail_turn, failed, first_message, item, note, notify, ready, refuse,
    start_turn,
};

const REFUSED: &str = "Codex refused the message.\nSend the message again.\nit is compacting";

/// Messages that have waited go to Codex as one text.
#[test]
fn a_text_is_named_by_its_last_message() -> TestResult {
    let mut talk = ready()?;
    talk.send_together(&["one", "two"]);
    let sent = &talk.take_lines()?[0]["params"];
    assert_eq!(sent["clientUserMessageId"], "2");

    accept(&mut talk, 3, "turn-1");
    start_turn(&mut talk, "turn-1");
    note(&mut talk, 2, "turn-1");
    end_turn(&mut talk, "turn-1");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}

#[test]
fn pictures_are_items_and_files_stand_in_the_text() -> TestResult {
    let text = |text: &str| json!({ "type": "text", "text": text });
    let picture = |path: &str| json!({ "type": "localImage", "path": path });
    let owned = str::to_owned;
    for (parts, items) in [
        (vec![Text(owned("a"))], vec![text("a")]),
        (vec![Text(owned(""))], vec![text("")]),
        (
            vec![
                Picture(owned("/1.png")),
                File(owned("/2")),
                File(owned("/3/")),
                Text(owned("a\nb")),
            ],
            vec![picture("/1.png"), text("/2\n/3/\na\nb")],
        ),
        (vec![Picture(owned("/1.png"))], vec![picture("/1.png")]),
        (vec![File(owned("/2"))], vec![text("/2")]),
        // Several messages. The files of the second one are below the text of the first one.
        (
            vec![Text(owned("a")), File(owned("/2")), Text(owned("b"))],
            vec![text("a\n\n/2\nb")],
        ),
        (
            vec![
                File(owned("/2")),
                Text(owned("a")),
                Picture(owned("/1.png")),
                Picture(owned("/4.png")),
                Text(owned("b")),
            ],
            vec![
                text("/2\na"),
                picture("/1.png"),
                picture("/4.png"),
                text("b"),
            ],
        ),
    ] {
        let mut talk = ready()?;
        talk.send_parts(&parts);
        let sent = &talk.take_lines()?[0]["params"]["input"];
        assert_eq!(*sent, Value::from(items), "{parts:?}");
    }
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
        let mut talk = Talk::start(Codex::new(CodexSettings::default()), earlier, None);
        if request == 2 {
            talk.receive(r#"{"id":1,"result":{}}"#);
        }
        refuse(&mut talk, request, "the disk is full");

        let reason = format!("{reason}\nthe disk is full");
        let case = format!("{earlier:?}, request {request}");
        let expected = [failed(&reason), Event::Waiting];
        assert_eq!(talk.take_events(), expected, "{case}");
        assert_eq!((talk.taken, talk.start_again), (0, true), "{case}");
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
        note(&mut talk, 3, "turn-1");
        end_turn(&mut talk, "turn-1");

        let expected = [failed(REFUSED), failed(REFUSED), Event::Waiting];
        assert_eq!(talk.take_events(), expected, "{refused:?}");
        assert_eq!((talk.taken, talk.start_again), (1, true), "{refused:?}");
    }
    Ok(())
}

#[test]
fn codex_waits_when_a_message_is_refused_after_the_turn_of_the_next_one() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    talk.send("two");
    accept(&mut talk, 4, "turn-1");
    start_turn(&mut talk, "turn-1");
    note(&mut talk, 2, "turn-1");
    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [], "the first message is still open");

    refuse(&mut talk, 3, "it is compacting");

    assert_eq!(talk.take_events(), [failed(REFUSED), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (0, true));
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
    note(&mut talk, 1, "turn-1");

    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}

#[test]
fn a_message_that_codex_skips_is_reported_with_the_next_one() -> TestResult {
    let mut talk = ready()?;
    first_message(&mut talk);
    for (request, message) in [(4, "two"), (5, "three")] {
        talk.send(message);
        accept(&mut talk, request, "turn-1");
    }

    note(&mut talk, 3, "turn-1");
    assert_eq!(talk.take_events(), [failed(DROPPED)]);
    end_turn(&mut talk, "turn-1");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}

#[test]
fn nothing_counts_as_taken_after_a_message_that_a_turn_has_left_out() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    talk.send("two");
    for (request, turn) in [(3, "turn-1"), (4, "turn-2")] {
        accept(&mut talk, request, turn);
        start_turn(&mut talk, turn);
        if turn == "turn-2" {
            note(&mut talk, 2, turn);
        }
        end_turn(&mut talk, turn);
    }

    assert_eq!(talk.take_events(), [failed(DROPPED), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (0, true));
    Ok(())
}

/// Codex also adds messages that nobody has sent from here, such as those of a schedule.
#[test]
fn a_message_from_elsewhere_changes_nothing() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    accept(&mut talk, 3, "turn-1");
    start_turn(&mut talk, "turn-1");

    for name in [Value::Null, json!("another client"), json!("7")] {
        let message = json!({"type": "userMessage", "id": "item-1", "clientId": name,
            "content": []});
        item(&mut talk, "item/started", message);
    }

    assert_eq!(talk.take_events(), []);
    assert_eq!((talk.taken, talk.start_again), (0, false));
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
fn a_message_that_was_accepted_for_a_turn_that_is_over_is_dropped() -> TestResult {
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
    fail_turn(&mut talk, "turn-1", &error);

    let reason = "Codex could not sign in.\n\
        Run \"codex login\" in a terminal, or check the key of your provider. \
        Then send the message again.\nthe token has expired";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}
