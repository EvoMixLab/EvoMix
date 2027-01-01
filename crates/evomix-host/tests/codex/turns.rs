//! How the turns of Codex follow each other, and when it waits.

use evomix_host::Event;
use evomix_host::Part::{File, Text};
use serde_json::json;

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{
    DROPPED, accept, end_turn, fail_turn, failed, first_message, note, notify, ready, start_turn,
};

#[test]
fn a_message_that_comes_when_a_turn_ends_gets_a_turn_of_its_own() -> TestResult {
    let mut talk = ready()?;
    first_message(&mut talk);
    talk.send("two");

    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [], "the second message is still open");

    accept(&mut talk, 4, "turn-2");
    start_turn(&mut talk, "turn-2");
    note(&mut talk, 2, "turn-2");
    end_turn(&mut talk, "turn-2");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}

/// Codex can begin a turn while it still finishes the one before.
#[test]
fn codex_waits_when_no_turn_runs_any_more() -> TestResult {
    for [first, last] in [["turn-1", "turn-2"], ["turn-2", "turn-1"]] {
        let mut talk = ready()?;
        first_message(&mut talk);
        talk.send("two");
        accept(&mut talk, 4, "turn-2");
        start_turn(&mut talk, "turn-2");
        note(&mut talk, 2, "turn-2");

        end_turn(&mut talk, first);
        assert_eq!(talk.take_events(), [], "{last} still runs");
        end_turn(&mut talk, last);

        assert_eq!(talk.take_events(), [Event::Waiting], "after {last}");
        assert_eq!((talk.taken, talk.start_again), (2, false));
    }
    Ok(())
}

/// Two messages, of which Codex notes the one for the next turn first.
fn noted_in_the_next_turn() -> TestResult<Talk> {
    let mut talk = ready()?;
    first_message(&mut talk);
    for (request, message, turn) in [(4, "two", "turn-1"), (5, "three", "turn-2")] {
        talk.send(message);
        accept(&mut talk, request, turn);
    }
    start_turn(&mut talk, "turn-2");
    note(&mut talk, 3, "turn-2");
    assert_eq!(talk.taken, 1, "the second message is still open");
    Ok(talk)
}

#[test]
fn a_turn_can_note_its_last_message_after_the_next_turn_has_begun() -> TestResult {
    let mut talk = noted_in_the_next_turn()?;

    note(&mut talk, 2, "turn-1");
    assert_eq!(talk.taken, 3);
    end_turn(&mut talk, "turn-1");
    end_turn(&mut talk, "turn-2");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn a_turn_can_leave_out_a_message_after_the_next_turn_has_begun() -> TestResult {
    let mut talk = noted_in_the_next_turn()?;

    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [failed(DROPPED)]);
    end_turn(&mut talk, "turn-2");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}

#[test]
fn a_noted_message_counts_although_its_turn_is_over_before_the_one_before() -> TestResult {
    for leaves_out_the_next in [false, true] {
        let mut talk = noted_in_the_next_turn()?;
        let mut expected = Vec::new();
        if leaves_out_the_next {
            talk.send("four");
            accept(&mut talk, 6, "turn-2");
            expected.push(failed(DROPPED));
        }
        end_turn(&mut talk, "turn-2");
        assert_eq!(talk.take_events(), expected);

        note(&mut talk, 2, "turn-1");
        end_turn(&mut talk, "turn-1");

        assert_eq!(talk.take_events(), [Event::Waiting]);
        assert_eq!((talk.taken, talk.start_again), (3, leaves_out_the_next));
    }
    Ok(())
}

#[test]
fn a_turn_can_be_over_before_codex_has_accepted_its_message() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");

    start_turn(&mut talk, "turn-1");
    note(&mut talk, 1, "turn-1");
    end_turn(&mut talk, "turn-1");
    accept(&mut talk, 3, "turn-1");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

/// Codex tells an error when it happens, and again at the end of its turn.
#[test]
fn an_error_is_reported_once_although_the_next_turn_has_begun() -> TestResult {
    let orders = [["turn-1", "turn-2"], ["turn-2", "turn-1"]];
    for (begins_first, ends) in [(true, orders[0]), (false, orders[0]), (false, orders[1])] {
        let mut talk = ready()?;
        first_message(&mut talk);
        talk.send("two");
        accept(&mut talk, 4, "turn-2");

        let error = |turn: &str| json!({"message": format!("{turn} has failed")});
        for turn in ["turn-1", "turn-2"] {
            if (turn == "turn-1") == begins_first {
                start_turn(&mut talk, "turn-2");
                note(&mut talk, 2, "turn-2");
            }
            let params = json!({"threadId": "mine", "turnId": turn, "error": error(turn),
                "willRetry": false});
            notify(&mut talk, "error", params);
        }
        for turn in ends {
            fail_turn(&mut talk, turn, &error(turn));
        }

        let [first, second] = [failed("turn-1 has failed"), failed("turn-2 has failed")];
        assert_eq!(talk.take_events(), [first, second, Event::Waiting]);
        assert_eq!((talk.taken, talk.start_again), (2, false));
    }
    Ok(())
}

/// Equal messages are told apart by their numbers, so each of them is taken on its own.
#[test]
fn equal_messages_are_each_taken_by_their_number() -> TestResult {
    let mut talk = ready()?;
    let parts = [Text("a".to_owned()), File("/f".to_owned())];
    talk.send_parts(&parts);
    talk.send_parts(&parts);
    let names: Vec<_> = talk
        .take_lines()?
        .iter()
        .map(|line| line["params"]["clientUserMessageId"].clone())
        .collect();
    assert_eq!(names, [json!("1"), json!("2")]);

    accept(&mut talk, 3, "turn-1");
    accept(&mut talk, 4, "turn-1");
    start_turn(&mut talk, "turn-1");
    note(&mut talk, 1, "turn-1");
    note(&mut talk, 2, "turn-1");
    end_turn(&mut talk, "turn-1");

    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}
