use evomix_host::Event;
use evomix_protocol::Why;
use serde_json::json;

use super::{COMMAND, END, GO_ON, ONCE, ask, ask_in, command};
use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{end_turn, fail_turn, first_message, notify, ready};

pub(super) fn withdrawn(id: u64) -> Event {
    Event::Withdrawn {
        id: id.to_string(),
        why: Why::Over,
    }
}

/// Codex does not wait for the answer to this request any more.
pub(super) fn resolve(talk: &mut Talk, thread: &str, id: u64) {
    let params = json!({"threadId": thread, "requestId": id});
    notify(talk, "serverRequest/resolved", params);
}

/// Codex works on a message, and waits for the answers to two requests.
fn two_requests() -> TestResult<Talk> {
    let mut talk = ready()?;
    first_message(&mut talk);
    talk.take_lines()?;
    for id in [0, 1] {
        ask(&mut talk, id, COMMAND, command("ls"));
    }
    assert_eq!(talk.take_events().len(), 2);
    Ok(talk)
}

#[test]
fn a_request_that_codex_has_settled_itself_is_withdrawn() -> TestResult {
    let mut talk = two_requests()?;

    resolve(&mut talk, "mine", 1);
    assert_eq!(talk.take_events(), [withdrawn(1)]);
    resolve(&mut talk, "mine", 1);
    assert_eq!(talk.take_events(), [], "only once");

    talk.answer("1", &ONCE);
    assert!(talk.take_lines()?.is_empty(), "the answer came too late");
    Ok(())
}

/// Codex also says this about every request that got an answer.
#[test]
fn a_request_with_an_answer_is_not_withdrawn() -> TestResult {
    let mut talk = two_requests()?;
    for (id, answer) in [(0, ONCE), (1, GO_ON)] {
        talk.answer(&id.to_string(), &answer);
        resolve(&mut talk, "mine", id);
    }
    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [Event::Waiting]);
    Ok(())
}

#[test]
fn a_refusal_that_ends_the_turn_withdraws_its_other_requests() -> TestResult {
    let mut talk = two_requests()?;
    ask_in(&mut talk, "mine", "turn-2", 2, COMMAND, command("ls"));
    talk.take_events();

    talk.answer("0", &END);
    assert_eq!(
        talk.take_events(),
        [withdrawn(1)],
        "not those of another turn"
    );
    talk.take_lines()?;

    // Codex tells only then that it has forgotten the other request.
    let turn = json!({"id": "turn-1", "status": "interrupted", "error": null});
    notify(
        &mut talk,
        "turn/completed",
        json!({"threadId": "mine", "turn": turn}),
    );
    resolve(&mut talk, "mine", 1);
    assert_eq!(talk.take_events(), [Event::Waiting], "without a failure");
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn what_is_open_when_a_turn_ends_is_withdrawn_before_codex_waits() -> TestResult {
    let mut talk = two_requests()?;
    end_turn(&mut talk, "turn-1");
    assert_eq!(
        talk.take_events(),
        [withdrawn(0), withdrawn(1), Event::Waiting]
    );

    let mut talk = two_requests()?;
    fail_turn(
        &mut talk,
        "turn-1",
        &json!({"message": "the model is gone"}),
    );
    let failed = Event::Failed("the model is gone".to_owned());
    let expected = [withdrawn(0), withdrawn(1), failed, Event::Waiting];
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

/// The identifiers of Codex can also be texts, and begin again after a start.
#[test]
fn an_identifier_is_used_as_codex_wrote_it() -> TestResult {
    let mut talk = ready()?;
    let params = json!({"threadId": "mine", "turnId": "turn-1", "itemId": "call-1",
        "command": "ls", "cwd": "/work"});
    for id in [json!("7"), json!(7)] {
        let request = json!({"id": id, "method": COMMAND, "params": params});
        talk.receive(&request.to_string());
    }
    talk.take_events();
    talk.answer("\"7\"", &ONCE);
    talk.answer("7", &GO_ON);
    let expected = [
        json!({"id": "7", "result": {"decision": "accept"}}),
        json!({"id": 7, "result": {"decision": "decline"}}),
    ];
    assert_eq!(talk.take_lines()?, expected);
    Ok(())
}
