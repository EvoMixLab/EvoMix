//! What Claude Code tells outside a prompt: its own work, the problems that it reports, and answers
//! that no request waits for.

use evomix_host::Event;
use serde_json::{Value, json};

use crate::TestResult;
use crate::talk::{Talk, chunk, failed, ready, text};

const MCP: &str = "The MCP server docs does not work.\n\
    Check it in the settings of Claude Code.\nCould not start";
const UNNAMED_MCP: &str = "An MCP server of Claude Code does not work.\n\
    Check it in the settings of Claude Code.\nCould not start";
const RATE_LIMIT: &str = "Claude Code has reached its usage limit.\n\
    Wait until the limit is reset, and then send the message again.\n\
    API Error: Rate limit reached";
const NOT_WAITED: &str = "Claude Code answered a request that EvoMix does not wait for.\n\
    If it happens again, update EvoMix.";
const UNREADABLE: &str = "Claude Code sent a notice that EvoMix cannot read.\n\
    If it happens again, update EvoMix.\n";

fn rate_limit() -> Value {
    json!({"code": -31001, "message": "Model API error: rate_limit",
        "data": {"kind": "rate_limit", "detail": "API Error: Rate limit reached"}})
}

fn own_work(talk: &mut Talk, state: &str) {
    talk.notify(
        "_evomix/own_work",
        json!({"sessionId": "s1", "state": state}),
    );
}

fn ended(talk: &mut Talk) {
    let params = json!({"sessionId": "s1", "state": "ended", "stopReason": "end_turn"});
    talk.notify("_evomix/own_work", params);
}

fn ended_with(talk: &mut Talk, error: Value) {
    let params = json!({"sessionId": "s1", "state": "ended", "error": error});
    talk.notify("_evomix/own_work", params);
}

fn problem(talk: &mut Talk, kind: &str, detail: &str) {
    let params = json!({"sessionId": "s1", "kind": kind, "server": "docs", "detail": detail});
    talk.notify("_evomix/problem", params);
}

#[test]
fn waiting_is_held_back_while_work_that_claude_code_started_itself_runs() -> TestResult {
    let mut talk = ready()?;
    assert!(!talk.is_at_work());
    own_work(&mut talk, "started");
    assert!(talk.is_at_work(), "it has not said anything yet");
    talk.update(chunk(Some("m1"), "Background"));
    assert_eq!(talk.take_events(), [text("Background")]);
    ended(&mut talk);
    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert!(!talk.is_at_work());
    Ok(())
}

#[test]
fn a_prompt_that_ends_during_work_of_claude_code_does_not_say_waiting_yet() -> TestResult {
    let mut talk = ready()?;
    talk.send("hello");
    talk.take_lines()?;
    own_work(&mut talk, "started");
    talk.taken();
    talk.stop(3, "end_turn");
    assert_eq!(talk.take_events(), [Event::Taken { through: 1 }]);
    ended(&mut talk);
    assert_eq!(talk.take_events(), [Event::Waiting]);
    Ok(())
}

#[test]
fn work_that_ends_with_an_error_says_so_and_then_waits() -> TestResult {
    let mut talk = ready()?;
    own_work(&mut talk, "started");
    ended_with(&mut talk, rate_limit());
    assert_eq!(talk.take_events(), [failed(RATE_LIMIT), Event::Waiting]);
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn a_problem_says_what_is_wrong_and_then_waits() -> TestResult {
    let mut talk = ready()?;
    problem(&mut talk, "mcp_server_failed", "Could not start");
    assert_eq!(talk.take_events(), [failed(MCP), Event::Waiting]);
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn a_problem_that_ended_claude_code_or_lost_an_event_starts_again() -> TestResult {
    let ended = "Claude Code has ended.\nSend a message to start it again.\nExit status 1";
    let missed = "EvoMix has missed an event of Claude Code.\n\
        Send a message to start Claude Code again. The conversation is complete.\nStop";
    let problems = [
        ("agent_ended", "Exit status 1", ended),
        ("hook_fault", "Stop", missed),
    ];
    for (kind, detail, reason) in problems {
        let mut talk = ready()?;
        problem(&mut talk, kind, detail);
        assert_eq!(
            talk.take_events(),
            [failed(reason), Event::Waiting],
            "{kind}"
        );
        assert!(talk.start_again, "{kind}");
    }
    Ok(())
}

#[test]
fn a_problem_while_a_prompt_waits_leaves_the_waiting_to_its_answer() -> TestResult {
    let mut talk = ready()?;
    talk.send("hello");
    talk.take_lines()?;
    problem(&mut talk, "mcp_server_failed", "Could not start");
    assert_eq!(talk.take_events(), [failed(MCP)]);
    talk.taken();
    talk.take_events();
    talk.stop(3, "end_turn");
    assert_eq!(talk.take_events(), [Event::Waiting]);
    Ok(())
}

#[test]
fn unknown_notices_and_notices_of_another_session_are_left_out() -> TestResult {
    let mut talk = ready()?;
    talk.notify("_evomix/something_new", json!({"sessionId": "s1"}));
    let other = json!({"sessionId": "other", "kind": "agent_ended", "detail": "x"});
    talk.notify("_evomix/problem", other);
    talk.notify(
        "_evomix/own_work",
        json!({"sessionId": "other", "state": "started"}),
    );
    problem(&mut talk, "mcp_server_failed", "Could not start");
    assert_eq!(talk.take_events(), [failed(MCP), Event::Waiting]);
    Ok(())
}

#[test]
fn an_answer_that_no_request_waits_for_is_reported() -> TestResult {
    let mut talk = ready()?;
    talk.answer(42, json!({}));
    assert_eq!(talk.take_events(), [failed(NOT_WAITED)]);
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn a_notice_of_work_with_an_unknown_state_is_reported() -> TestResult {
    let mut talk = ready()?;
    own_work(&mut talk, "paused");
    let events = talk.take_events();
    let [Event::Failed(reason)] = events.as_slice() else {
        panic!("one failure, not {events:?}");
    };
    assert!(reason.starts_with(UNREADABLE), "{reason}");
    Ok(())
}

#[test]
fn a_problem_that_ends_claude_code_also_ends_the_work_that_it_started() -> TestResult {
    for kind in ["agent_ended", "hook_fault"] {
        let mut talk = ready()?;
        own_work(&mut talk, "started");
        talk.update(chunk(Some("m1"), "Background"));
        talk.take_events();
        problem(&mut talk, kind, "Stop");
        let events = talk.take_events();
        assert_eq!(events.last(), Some(&Event::Waiting), "{kind}: {events:?}");
        assert!(talk.start_again, "{kind}");
    }
    Ok(())
}

#[test]
fn an_end_of_work_that_a_problem_has_ended_is_not_reported_again() -> TestResult {
    let mut talk = ready()?;
    own_work(&mut talk, "started");
    problem(&mut talk, "agent_ended", "Stop");
    assert_eq!(talk.take_events().last(), Some(&Event::Waiting));
    let error = json!({"code": -31000, "message": "Claude Code has ended",
        "data": {"kind": "agent_ended", "detail": "Stop"}});
    ended_with(&mut talk, error);
    assert!(talk.take_events().is_empty(), "the end is reported once");
    Ok(())
}

/// The problem comes before the answer to the prompt that it ends. The person reads one failure, the one that says more.
#[test]
fn an_end_while_a_prompt_waits_is_told_once() -> TestResult {
    let detail = "Claude Code did not accept the message within 30 seconds and was ended.";
    let ended = format!("Claude Code has ended.\nSend a message to start it again.\n{detail}");
    let not_accepted =
        format!("Claude Code did not accept the message.\nSend the message again.\n{detail}");
    for (kind, reason) in [
        ("agent_ended", &ended),
        ("message_not_accepted", &not_accepted),
    ] {
        let mut talk = ready()?;
        talk.send("hello");
        talk.take_lines()?;
        problem(&mut talk, "agent_ended", detail);
        assert!(talk.take_events().is_empty(), "{kind}: the answer follows");
        assert!(talk.start_again, "{kind}");
        let data = json!({"kind": kind, "detail": detail});
        talk.fail(3, json!({"code": -31000, "message": kind, "data": data}));
        assert_eq!(
            talk.take_events(),
            [failed(reason), Event::Waiting],
            "{kind}"
        );
    }
    Ok(())
}

#[test]
fn an_end_that_the_answer_of_a_stopped_prompt_leaves_out_is_told_with_it() -> TestResult {
    for taken_before in [true, false] {
        let mut talk = ready()?;
        talk.send("hello");
        talk.take_lines()?;
        if taken_before {
            talk.taken();
            talk.take_events();
        }
        problem(&mut talk, "agent_ended", "It did not stop in time.");
        talk.stop(3, "cancelled");
        let reason =
            "Claude Code has ended.\nSend a message to start it again.\nIt did not stop in time.";
        assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
        assert!(talk.start_again);
    }
    Ok(())
}

#[test]
fn an_end_without_a_start_changes_nothing() -> TestResult {
    let mut talk = ready()?;
    ended(&mut talk);
    ended_with(&mut talk, rate_limit());
    let events = talk.take_events();
    assert!(events.is_empty(), "nothing is reported, not {events:?}");
    talk.update(chunk(Some("m1"), "still here"));
    assert_eq!(talk.take_events(), [text("still here")]);
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn a_problem_without_the_name_of_its_server_does_not_invent_one() -> TestResult {
    let mut talk = ready()?;
    let params =
        json!({"sessionId": "s1", "kind": "mcp_server_failed", "detail": "Could not start"});
    talk.notify("_evomix/problem", params);
    assert_eq!(talk.take_events(), [failed(UNNAMED_MCP), Event::Waiting]);
    Ok(())
}
