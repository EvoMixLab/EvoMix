use evomix_host::Event;
use evomix_protocol::Why;
use serde_json::json;

use super::{
    COMMAND, END, GO_ON, ONCE, RIGHTS, TOOL, ask, ask_in, begin_command, command, interrupt,
    line_for, with,
};
use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{end_turn, fail_turn, failed, first_message, notify, ready, start_turn};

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

pub(super) fn interrupted(talk: &mut Talk, turn: &str) {
    let turn = json!({"id": turn, "status": "interrupted", "error": null});
    let params = json!({"threadId": "mine", "turn": turn});
    notify(talk, "turn/completed", params);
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
    ask_in(&mut talk, "other", "turn-7", 2, COMMAND, command("ls"));
    talk.receive(r#"{"id":"other","result":{"thread":{"agentNickname":"Pauli"}}}"#);
    talk.take_events();

    talk.answer("0", &END);
    assert_eq!(
        talk.take_events(),
        [withdrawn(1)],
        "not those of a subagent"
    );
    talk.take_lines()?;

    // Codex tells only then that it has forgotten the other request.
    interrupted(&mut talk, "turn-1");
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

/// A person could allow a harmless command, and Codex would run the other one.
#[test]
fn two_requests_for_the_same_call_are_both_refused() -> TestResult {
    let same = |line: &str| with(command(line), "itemId", json!("call-1"));
    let part = |name: &str| with(same("ls"), "approvalId", json!(name));
    let declined = |id: u64| [json!({"id": id, "result": {"decision": "decline"}})];
    let reason = "Codex used one name for two requests, so an answer could reach the wrong one.\n\
        EvoMix refused both.";
    let mut talk = ready()?;
    ask(&mut talk, 0, COMMAND, same("ls"));
    ask(&mut talk, 1, COMMAND, part("part-1"));
    ask(&mut talk, 2, COMMAND, part("part-2"));
    assert_eq!(talk.take_events().len(), 3, "these are not the same");

    ask(&mut talk, 3, COMMAND, same("rm -r a"));
    assert_eq!(talk.take_lines()?, declined(3));
    assert_eq!(talk.take_events(), [withdrawn(0), failed(reason)]);
    let unreadable = with(part("part-1"), "cwd", json!(null));
    ask(&mut talk, 4, COMMAND, unreadable);
    assert_eq!(talk.take_lines()?, declined(4));
    assert_eq!(talk.take_events(), [withdrawn(1), failed(reason)]);

    ask_in(&mut talk, "other", "turn-7", 5, COMMAND, part("part-2"));
    talk.take_lines()?;
    assert_eq!(talk.take_events(), [], "this is another thread");
    ask_in(&mut talk, "other", "turn-7", 6, COMMAND, part("part-2"));
    assert_eq!(talk.take_lines()?, declined(6));
    assert_eq!(
        talk.take_events(),
        [failed(reason)],
        "nobody has heard of the first"
    );
    talk.receive(r#"{"id":"other","result":{"thread":{"agentNickname":"Pauli"}}}"#);
    assert_eq!(talk.take_events(), []);
    Ok(())
}

/// Codex drops the requests of a thread when it begins a turn, also if it still finishes the last one.
#[test]
fn a_new_turn_withdraws_what_is_open() -> TestResult {
    let mut talk = two_requests()?;
    start_turn(&mut talk, "turn-2");
    assert_eq!(talk.take_events(), [withdrawn(0), withdrawn(1)]);

    ask_in(&mut talk, "mine", "turn-2", 2, COMMAND, command("ls"));
    talk.take_events();
    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [], "this one came after the new turn");
    end_turn(&mut talk, "turn-2");
    assert_eq!(talk.take_events(), [withdrawn(2), Event::Waiting]);

    let mut talk = two_requests()?;
    start_turn(&mut talk, "turn-2");
    end_turn(&mut talk, "turn-2");
    ask(&mut talk, 2, COMMAND, command("ls"));
    talk.take_events();
    end_turn(&mut talk, "turn-1");
    let expected = [withdrawn(2), Event::Waiting];
    assert_eq!(talk.take_events(), expected, "the other way round");
    Ok(())
}

/// The first turn is over, and `turn-2` runs.
fn second_turn() -> TestResult<Talk> {
    let mut talk = ready()?;
    first_message(&mut talk);
    end_turn(&mut talk, "turn-1");
    start_turn(&mut talk, "turn-2");
    talk.take_events();
    talk.take_lines()?;
    Ok(talk)
}

/// A script of the first turn goes on, and asks for its own turn.
fn late_request() -> TestResult<Talk> {
    let mut talk = second_turn()?;
    ask(&mut talk, 0, COMMAND, command("ls"));
    assert_eq!(talk.take_events().len(), 1);
    Ok(talk)
}

#[test]
fn a_request_of_an_earlier_turn_ends_with_the_one_that_runs() -> TestResult {
    let mut talk = late_request()?;
    end_turn(&mut talk, "turn-2");
    assert_eq!(talk.take_events(), [withdrawn(0), Event::Waiting]);
    Ok(())
}

/// `cancel` would only end the turn that the request names.
#[test]
fn a_refusal_of_such_a_request_ends_the_turn_that_runs() -> TestResult {
    let mut talk = late_request()?;
    talk.answer("0", &END);
    assert_eq!(talk.take_lines()?, [interrupt("turn-2")]);

    talk.receive(r#"{"id":"interrupt:turn-2","result":{}}"#);
    assert_eq!(talk.take_events(), [], "this answers no message");
    interrupted(&mut talk, "turn-2");
    resolve(&mut talk, "mine", 0);
    assert_eq!(talk.take_events(), [Event::Waiting], "without a failure");
    assert!(!talk.start_again);

    for answer in [ONCE, GO_ON] {
        let mut talk = late_request()?;
        talk.answer("0", &answer);
        let lines = talk.take_lines()?;
        assert!(lines[0]["result"]["decision"].is_string(), "{lines:?}");
    }
    Ok(())
}

#[test]
fn a_turn_that_codex_does_not_end_is_reported() -> TestResult {
    let error = json!({"id": "interrupt:turn-2", "error": {"code": -32600, "message": "No."}});
    let mut talk = late_request()?;
    talk.answer("0", &END);
    talk.receive(&error.to_string());
    let reason = "Codex could not end its turn.\n\
        Stop the agent, and then send a message to go on.\nNo.";
    assert_eq!(talk.take_events(), [failed(reason)]);

    let mut talk = late_request()?;
    talk.answer("0", &END);
    end_turn(&mut talk, "turn-2");
    talk.take_events();
    talk.receive(&error.to_string());
    assert_eq!(talk.take_events(), [], "the turn has ended by itself");
    Ok(())
}

/// `turn/interrupt` would be an error then, and Codex would go on waiting for the answer. With `cancel`,
/// Codex 0.160.0 ends a turn that has begun in the meantime. The host gives it no message after such a
/// refusal until it hears that Codex waits.
#[test]
fn a_refusal_without_a_turn_leaves_codex_waiting() -> TestResult {
    let wants = json!({"permissions": {"network": {"enabled": true}}});
    let uses = json!({"serverName": "math", "mode": "form",
        "requestedSchema": {"type": "object", "properties": {}},
        "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "add"}});
    for (method, params, refused) in [
        (COMMAND, command("ls"), json!({"decision": "decline"})),
        (RIGHTS, wants, json!({"permissions": {}, "scope": "turn"})),
        (
            TOOL,
            uses,
            json!({"action": "decline", "content": null, "_meta": null}),
        ),
    ] {
        let mut talk = second_turn()?;
        end_turn(&mut talk, "turn-2");
        ask(&mut talk, 0, method, params);
        talk.take_events();
        let expected = json!({"id": 0, "result": refused});
        assert_eq!(line_for(&mut talk, &END)?, expected);
        assert_eq!(talk.take_events(), [Event::Waiting]);
    }
    Ok(())
}

/// No turn ends after such a tool, so nothing else would say that Codex waits.
#[test]
fn a_script_that_goes_on_after_its_turn_leaves_codex_waiting() -> TestResult {
    let mut talk = second_turn()?;
    begin_command(&mut talk);
    assert_eq!(talk.take_events().len(), 1, "a turn still runs");

    let mut talk = second_turn()?;
    end_turn(&mut talk, "turn-2");
    talk.take_events();
    begin_command(&mut talk);
    let events = talk.take_events();
    let waits = matches!(
        events.as_slice(),
        [Event::ToolStarted { .. }, Event::Waiting]
    );
    assert!(waits, "{events:?}");
    Ok(())
}

/// The identifiers of Codex can also be texts, and begin again after a start.
#[test]
fn an_identifier_is_used_as_codex_wrote_it() -> TestResult {
    let mut talk = ready()?;
    for (id, call) in [(json!("7"), "call-1"), (json!(7), "call-2")] {
        let params = json!({"threadId": "mine", "turnId": "turn-1", "itemId": call,
            "command": "ls", "cwd": "/work"});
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
