//! What ends a request that nobody has answered.

use std::time::Duration;

use evomix_host::Event;
use evomix_protocol::{Answer, Why};
use serde_json::{Value, json};

use super::{ID, bash, cancelled, from_subagent, numbered, terminal_question};
use crate::TestResult;
use crate::talk::{Talk, failed, ready};

const HALF_AN_HOUR: Duration = Duration::from_secs(30 * 60);

/// The server does not wait any more for the answer to this request.
fn cancel(talk: &mut Talk, id: &str) {
    talk.notify("$/cancel_request", json!({ "requestId": id }));
}

fn withdrawn(id: &str, why: Why) -> Event {
    Event::Withdrawn {
        id: json!(id).to_string(),
        why,
    }
}

/// A turn that waits for these requests.
fn waiting_for(requests: impl IntoIterator<Item = Value>) -> TestResult<Talk> {
    let mut talk = ready()?;
    talk.send("go");
    talk.taken();
    for request in requests {
        talk.receive(request);
    }
    talk.take_lines()?;
    talk.take_events();
    Ok(talk)
}

fn own_work(talk: &mut Talk, state: &str) {
    talk.notify(
        "_evomix/own_work",
        json!({"sessionId": "s1", "state": state}),
    );
}

#[test]
fn a_cancelled_request_is_withdrawn_once() -> TestResult {
    for request in [bash("ls"), from_subagent(bash("ls")), terminal_question()] {
        let mut talk = waiting_for([request])?;
        cancel(&mut talk, "p1");
        assert_eq!(talk.take_events(), [withdrawn("p1", Why::Over)]);
        assert_eq!(talk.take_lines()?, [cancelled("p1")]);

        cancel(&mut talk, "p1");
        talk.decide(ID, &Answer::Allow { grants: Vec::new() });
        assert_eq!(talk.take_events(), []);
        assert!(talk.take_lines()?.is_empty(), "it has its answer");
    }
    Ok(())
}

#[test]
fn only_the_cancelled_request_ends() -> TestResult {
    let mut talk = waiting_for([bash("a"), numbered(bash("b"), "p2")])?;
    cancel(&mut talk, "p2");
    assert_eq!(talk.take_events(), [withdrawn("p2", Why::Over)]);
    cancel(&mut talk, "p9");
    assert_eq!(talk.take_events(), []);
    talk.take_lines()?;
    talk.decide(ID, &Answer::Allow { grants: Vec::new() });
    assert_eq!(talk.take_lines()?.len(), 1, "the other one waits");
    Ok(())
}

#[test]
fn an_answered_request_is_not_withdrawn() -> TestResult {
    let mut talk = waiting_for([bash("ls")])?;
    talk.decide(ID, &Answer::Allow { grants: Vec::new() });
    talk.take_lines()?;
    cancel(&mut talk, "p1");
    talk.stop(3, "end_turn");
    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert!(talk.take_lines()?.is_empty());
    Ok(())
}

/// Until nobody has to keep the limit any more, it ends a request after half an hour.
#[tokio::test(start_paused = true)]
async fn a_request_that_meets_the_limit_of_the_server_has_expired() -> TestResult {
    let mut talk = waiting_for([bash("ls"), numbered(terminal_question(), "q1")])?;
    tokio::time::advance(HALF_AN_HOUR - Duration::from_secs(60)).await;
    talk.receive(numbered(bash("b"), "p2"));
    talk.take_events();
    tokio::time::advance(Duration::from_secs(59)).await;
    for id in ["p1", "p2", "q1"] {
        cancel(&mut talk, id);
    }
    let expected = [
        withdrawn("p1", Why::Expired),
        withdrawn("p2", Why::Over),
        withdrawn("q1", Why::Over),
    ];
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

/// The server cancels them too, but that can come later. A subagent goes on after the turn.
#[test]
fn the_end_of_the_turn_withdraws_what_claude_code_itself_has_asked() -> TestResult {
    let mut talk = waiting_for([
        bash("a"),
        numbered(from_subagent(bash("b")), "p2"),
        numbered(terminal_question(), "p3"),
    ])?;
    talk.stop(3, "end_turn");
    let over = [
        withdrawn("p1", Why::Over),
        withdrawn("p3", Why::Over),
        Event::Waiting,
    ];
    assert_eq!(talk.take_events(), over);
    assert_eq!(talk.take_lines()?, [cancelled("p1"), cancelled("p3")]);

    cancel(&mut talk, "p1");
    cancel(&mut talk, "p2");
    assert_eq!(talk.take_events(), [withdrawn("p2", Why::Over)]);
    Ok(())
}

#[test]
fn a_turn_that_fails_withdraws_before_it_says_so() -> TestResult {
    let mut talk = waiting_for([bash("a")])?;
    let error = json!({"code": -31001, "message": "x",
        "data": {"kind": "rate_limit", "detail": "API Error: Rate limit reached"}});
    talk.fail(3, error);
    let limit = "Claude Code has reached its usage limit.\n\
        Wait until the limit is reset, and then send the message again.\n\
        API Error: Rate limit reached";
    let expected = [withdrawn("p1", Why::Over), failed(limit), Event::Waiting];
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

/// The turn is over, but Claude Code still works, and the request can belong to that.
#[test]
fn a_request_stays_open_while_claude_code_works() -> TestResult {
    let mut talk = waiting_for([])?;
    own_work(&mut talk, "started");
    talk.receive(bash("a"));
    talk.take_events();
    talk.stop(3, "end_turn");
    assert_eq!(talk.take_events(), []);
    assert!(talk.take_lines()?.is_empty());
    own_work(&mut talk, "ended");
    assert_eq!(
        talk.take_events(),
        [withdrawn("p1", Why::Over), Event::Waiting]
    );
    Ok(())
}
