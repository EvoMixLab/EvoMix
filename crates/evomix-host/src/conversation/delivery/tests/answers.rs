use evomix_protocol::Answer;

use super::*;

#[test]
fn an_answer_is_passed_on_as_it_is() {
    let mut delivery = asked::<false>("go");
    assert_eq!(delivery.receive("ask a"), reaction([], [asked_event("a")]));

    let answer = Answer::Allow { grants: Vec::new() };
    assert_eq!(
        delivery.answer("a", &answer, None, false),
        reaction(["answer a Allow { grants: [] }"], [])
    );
}

#[test]
fn a_refusal_reason_waits_for_the_agent_to_take_messages_like_any_other() {
    let mut delivery = asked::<false>("go");
    delivery.receive("ask a");

    let refusal = Answer::Refuse {
        reason: None,
        goes_on: true,
    };
    // The agent is still working on "go", so the reason waits, and the refusal goes on at once.
    let reason = Some((2, message("not now")));
    assert_eq!(
        delivery.answer("a", &refusal, reason, false),
        reaction(["answer a Refuse { reason: None, goes_on: true }"], [])
    );
    assert_eq!(
        delivery.receive("waiting"),
        reaction(["not now"], [taken(1)])
    );
}

#[test]
fn a_refusal_reason_goes_before_the_refusal_when_the_agent_takes_messages_while_it_works() {
    let mut delivery = asked::<true>("go");
    delivery.receive("ask a");

    let refusal = Answer::Refuse {
        reason: None,
        goes_on: true,
    };
    let reason = Some((2, message("not now")));
    assert_eq!(
        delivery.answer("a", &refusal, reason, false),
        reaction(
            ["not now", "answer a Refuse { reason: None, goes_on: true }"],
            []
        )
    );
}

#[test]
fn a_refusal_that_ends_the_turn_holds_new_messages_until_the_agent_waits() {
    let mut delivery = asked::<true>("go");
    delivery.receive("ask a");

    let refusal = Answer::Refuse {
        reason: None,
        goes_on: false,
    };
    assert_eq!(
        delivery.answer("a", &refusal, None, true),
        reaction(["answer a Refuse { reason: None, goes_on: false }"], [])
    );
    assert_eq!(delivery.message(2, message("more")), Reaction::default());
    assert_eq!(delivery.receive("waiting"), reaction(["more"], [taken(1)]));
}

/// The reason is the last word in the conversation then, and nothing else says that the agent missed it.
#[test]
fn a_refusal_reason_after_an_error_is_missed() {
    let mut delivery = asked::<true>("go");
    delivery.receive("taken, ask a");
    delivery.message(2, message("more"));
    delivery.receive("failed, again");

    let refusal = Answer::Refuse {
        reason: None,
        goes_on: true,
    };
    delivery.answer("a", &refusal, Some((3, message("not now"))), false);

    let end = delivery.receive("waiting");
    let expected = vec![missed(), Event::Waiting];
    assert_eq!((end.events, end.stop), (expected, true));
}

/// It gets the text again after the next start, so a refusal can end the turn.
#[test]
fn a_text_that_the_agent_has_refused_is_not_open() {
    let mut delivery = asked::<true>("go");
    delivery.receive("taken, ask a");
    delivery.message(2, message("more"));
    assert!(delivery.has_open_text());

    delivery.receive("failed, again");
    assert!(!delivery.has_open_text());
}

#[test]
fn a_text_is_open_until_the_agent_takes_it() {
    let mut delivery = asked::<true>("go");
    assert!(delivery.has_open_text());

    assert_eq!(delivery.receive("taken"), reaction([], [taken(1)]));
    assert!(!delivery.has_open_text());
}
