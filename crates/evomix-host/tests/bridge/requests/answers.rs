//! The line that the server gets for each answer of a person.

use evomix_host::Event;
use evomix_protocol::Answer;
use serde_json::{Value, json};

use super::{ID, answered, bash, from_subagent, permission};
use crate::TestResult;
use crate::talk::{Talk, ready};

const ONCE: Answer = Answer::Allow { grants: Vec::new() };

fn refuse(reason: Option<&str>, goes_on: bool) -> Answer {
    Answer::Refuse {
        reason: reason.map(str::to_owned),
        goes_on,
    }
}

/// The result with this option.
fn selected(option: &str) -> Value {
    json!({"outcome": {"outcome": "selected", "optionId": option}})
}

fn with_reason(mut result: Value, reason: &str) -> Value {
    result["_meta"] = json!({"evomix/reason": reason});
    result
}

/// A message of the person has led to this request.
fn in_a_turn(request: Value) -> TestResult<Talk> {
    let mut talk = ready()?;
    talk.send("go");
    talk.taken();
    talk.receive(request);
    talk.take_lines()?;
    talk.take_events();
    Ok(talk)
}

#[test]
fn every_answer_has_its_option() -> TestResult {
    let cases = [
        (ONCE, selected("allow-once")),
        (Answer::Allow { grants: vec![0] }, selected("allow-session")),
        (refuse(None, false), selected("reject-and-stop")),
        (refuse(None, true), selected("reject-once")),
        (
            refuse(Some("Use pnpm"), true),
            with_reason(selected("reject-with-reason"), "Use pnpm"),
        ),
        (
            refuse(Some("Use pnpm"), false),
            with_reason(selected("reject-and-stop"), "Use pnpm"),
        ),
    ];
    for (answer, result) in cases {
        let mut talk = in_a_turn(bash("npm test"))?;
        talk.decide(ID, &answer);
        assert_eq!(talk.take_lines()?, [answered("p1", result)]);
        assert_eq!(
            talk.take_events(),
            [],
            "the host tells that it was answered"
        );

        talk.decide(ID, &ONCE);
        assert!(talk.take_lines()?.is_empty(), "one answer counts");
    }
    Ok(())
}

#[test]
fn an_answer_to_a_subagent_has_its_option() -> TestResult {
    for (answer, option) in [(ONCE, "allow-once"), (refuse(None, true), "reject-once")] {
        let mut talk = in_a_turn(from_subagent(bash("ls")))?;
        talk.decide(ID, &answer);
        assert_eq!(talk.take_lines()?, [answered("p1", selected(option))]);
    }
    Ok(())
}

/// A subagent goes on after the turn, so its answer ends nothing.
#[test]
fn an_answer_to_a_subagent_after_the_turn_goes_only_to_it() -> TestResult {
    let mut talk = in_a_turn(from_subagent(bash("ls")))?;
    talk.stop(3, "end_turn");
    assert_eq!(talk.take_events(), [Event::Waiting], "the request stays");
    talk.decide(ID, &ONCE);
    assert_eq!(talk.take_lines()?, [answered("p1", selected("allow-once"))]);
    assert_eq!(talk.take_events(), []);
    Ok(())
}

/// Claude Code ends its turn, and nothing has failed.
#[test]
fn a_refusal_that_ends_the_turn_lets_claude_code_wait() -> TestResult {
    let mut talk = in_a_turn(permission("ExitPlanMode", json!({"plan": "a"})))?;
    talk.decide(ID, &refuse(None, false));
    talk.take_lines()?;
    assert_eq!(talk.take_events(), [], "the turn has not ended yet");
    talk.stop(3, "refusal");
    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert!(!talk.start_again, "the session goes on");
    Ok(())
}

/// The host holds back every message until Claude Code waits, and no turn would say so.
#[test]
fn a_refusal_without_a_turn_says_that_claude_code_waits() -> TestResult {
    let mut talk = ready()?;
    talk.receive(bash("ls"));
    talk.take_events();
    talk.decide(ID, &refuse(None, false));
    assert_eq!(
        talk.take_lines()?,
        [answered("p1", selected("reject-and-stop"))]
    );
    assert_eq!(talk.take_events(), [Event::Waiting]);
    Ok(())
}
