//! A request names a tool call only if the agent has reported that call since it started.

use super::*;

#[test]
fn a_request_keeps_a_call_that_the_agent_has_reported() {
    let mut delivery = asked::<false>("go");
    assert_eq!(
        delivery.receive("tool t1"),
        reaction([], [tool_started("t1")])
    );
    assert_eq!(
        delivery.receive("ask with a t1"),
        reaction([], [asked_with("a", Some("t1"))])
    );
}

#[test]
fn a_request_loses_a_call_that_the_agent_has_not_reported() {
    let mut delivery = asked::<false>("go");
    assert_eq!(
        delivery.receive("ask with a t9"),
        reaction([], [asked_event("a")])
    );
}

#[test]
fn a_call_from_an_earlier_start_does_not_count() {
    let mut delivery = asked::<false>("go");
    delivery.receive("tool t1");
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
        choices: Choices::default(),
    };
    assert_eq!(delivery.start(&setup), reaction(["hello"], []));
    assert_eq!(
        delivery.receive("ask with a t1"),
        reaction([], [asked_event("a")])
    );
}
