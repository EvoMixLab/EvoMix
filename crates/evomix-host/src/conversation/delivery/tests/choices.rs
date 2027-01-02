//! What a person chooses counts for the next message, and for all of it.

use evomix_protocol::Answer;

use super::files::{found, looks};
use super::*;
use crate::Choices;

/// What the agent gets for [`refused`].
const REFUSAL: &str = "answer q Refuse { reason: None, goes_on: true }";

/// The agent takes `next` with the next text, and `later` only after a new start.
fn model(name: &str) -> Choices {
    Choices {
        model: Some(name.to_owned()),
        ..Choices::default()
    }
}

/// An agent that has answered a message, and waits.
fn answered() -> Delivery<Small<true>> {
    let mut delivery = asked("a");
    delivery.receive("taken, x, waiting");
    delivery
}

/// A person refuses what the agent asks with `q`, and the reason is message 2.
fn refused(delivery: &mut Delivery<Small<true>>) -> Reaction {
    let refusal = Answer::Refuse {
        reason: None,
        goes_on: true,
    };
    delivery.answer("q", &refusal, Some((2, message("b"))), false)
}

/// The agent gets this text, and what was chosen counts for it.
fn counts(text: &str) -> Reaction {
    Reaction {
        choice_counts: true,
        ..reaction([text], [])
    }
}

/// The agent has to go, and has not got every message.
fn goes<const LINES: usize>(lines: [&str; LINES]) -> Reaction {
    Reaction {
        stop: true,
        ..reaction(lines, [missed(), Event::Waiting])
    }
}

#[test]
fn a_person_can_choose_only_while_the_agent_waits() {
    let mut delivery = begun::<true>(&["a"]);
    assert!(delivery.is_at_work(), "it starts");
    delivery.receive("ready");
    assert!(delivery.is_at_work(), "it has a message");
    delivery.receive("taken, x");
    assert!(delivery.is_at_work(), "it answers");
    delivery.receive("waiting");
    assert!(!delivery.is_at_work());
    delivery.receive("thinks");
    assert!(delivery.is_at_work(), "it has begun something by itself");
    delivery.receive("waiting");
    assert!(!delivery.is_at_work());

    delivery.message(2, message_with("b", &["f"]));
    assert!(delivery.is_at_work(), "somebody looks at the files");
}

#[test]
fn a_choice_waits_until_the_agent_gets_a_message() {
    let mut delivery = answered();
    assert!(delivery.choose(&model("next")));
    assert!(matches!(delivery.takes_next(), Ok(true)));

    assert_eq!(delivery.message(2, message("b")), counts("b"));
    assert_eq!(delivery.message(3, message("c")), reaction(["c"], []));

    let mut delivery = answered();
    assert!(delivery.choose(&model("later")));
    assert!(matches!(delivery.takes_next(), Ok(false)));
    assert!(!delivery.choose(&model("now")), "it was taken back");
    assert!(matches!(delivery.takes_next(), Ok(true)));
}

#[test]
fn a_message_after_a_choice_does_not_join_what_the_agent_does_by_itself() {
    for (name, begins, takes_it_then) in [
        ("next", "y", true),
        ("later", "y", false),
        ("next", "thinks", true),
        ("later", "thinks", false),
    ] {
        let mut delivery = answered();
        delivery.choose(&model(name));

        delivery.receive(begins);

        let refused = delivery.takes_next();
        assert!(matches!(refused, Err(SendError::AtWork)), "{refused:?}");
        delivery.receive("waiting");
        let then = delivery.takes_next();
        assert!(
            matches!(then, Ok(takes) if takes == takes_it_then),
            "{then:?}"
        );
    }
}

/// While somebody looks at its files, the agent can begin to work by itself.
#[test]
fn a_text_with_other_values_begins_an_answer_of_its_own() {
    for begins in ["y", "thinks"] {
        let mut delivery = answered();
        delivery.choose(&model("next"));
        delivery.message(2, message_with("b", &["f"]));
        delivery.receive(begins);

        let given = delivery.found(found(&[&["f"]]));

        assert_eq!(given, Reaction::default(), "{begins}");
        assert_eq!(delivery.receive("waiting"), looks(&[&["f"]], []));
        let given = delivery.found(found(&[&["f"]]));
        let expected = Reaction {
            choice_counts: true,
            ..reaction(["file /f", "b"], [])
        };
        assert_eq!(given, expected);
    }
}

/// The agent asks after it has begun something by itself. The reason for a refusal is a message, too.
#[test]
fn a_reason_with_other_values_waits_for_the_end_of_the_turn() {
    let mut delivery = answered();
    delivery.choose(&model("next"));
    delivery.receive("y, ask q");
    assert_eq!(refused(&mut delivery), reaction([REFUSAL], []));
    assert_eq!(delivery.receive("waiting"), counts("b"));

    let mut delivery = answered();
    delivery.choose(&model("later"));
    delivery.receive("y, ask q");
    assert_eq!(refused(&mut delivery), reaction([REFUSAL], []));
    assert_eq!(delivery.receive("waiting"), goes([]));
}

/// Something that the agent has left behind can ask after its turn. Then no turn will end.
#[test]
fn an_agent_without_a_turn_goes_at_once_if_it_cannot_get_the_reason() {
    let mut delivery = answered();
    delivery.receive("ask q");
    delivery.choose(&model("later"));

    assert_eq!(refused(&mut delivery), goes([REFUSAL]));
}

/// Otherwise the session would be finished.
#[test]
fn a_reason_that_reaches_nobody_is_told_also_after_an_error() {
    let mut delivery = asked::<true>("a");
    delivery.receive("ask q, failed");

    assert_eq!(refused(&mut delivery), reaction([REFUSAL], []));

    assert_eq!(delivery.receive("waiting"), goes([]));
}

/// Only a choice makes a message wait for that.
#[test]
fn a_message_without_a_choice_goes_to_an_agent_that_has_not_said_anything() {
    let mut delivery = asked::<false>("a");
    delivery.receive("taken, x, waiting");
    delivery.receive("thinks");

    assert_eq!(delivery.message(2, message("b")), reaction(["b"], []));
}
