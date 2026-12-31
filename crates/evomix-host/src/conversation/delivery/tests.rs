mod files;

use std::path::Path;

use super::*;
use crate::{AttachmentKind, MessageId, Version};

/// An agent whose lines are the texts that it gets. It reads what its adapter should say, such as
/// `taken, x`.
#[derive(Default)]
struct Small<const WHILE_WORKING: bool, const LONGEST: usize = 10> {
    /// The texts that it has not dealt with.
    open: VecDeque<RangeInclusive<u64>>,
}

impl<const WHILE_WORKING: bool, const LONGEST: usize> Agent for Small<WHILE_WORKING, LONGEST> {
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "small";
    const LOWEST_VERSION: Version = Version::new(1, 0, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = WHILE_WORKING;
    const LONGEST_TEXT: usize = LONGEST;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        Vec::new()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        step(["hello"], [])
    }

    fn send(&mut self, messages: RangeInclusive<u64>, input: &[Part]) -> Step {
        self.open.push_back(messages);
        let line = |part: &Part| match part {
            Part::Text(text) => text.clone(),
            Part::Picture(path) => format!("picture {path}"),
            Part::File(path) => format!("file {path}"),
        };
        Step {
            lines: input.iter().map(line).collect(),
            ..Step::default()
        }
    }

    fn receive(&mut self, line: &str) -> Step {
        let mut all = Step::default();
        for word in line.split(", ") {
            let mut next = || self.open.pop_front().unwrap_or(0..=0);
            all.events.push(match word {
                "taken" => taken(*next().end()),
                "blocked" => blocked(next()),
                "ready" => ready(),
                "failed" => failed(),
                "waiting" => Event::Waiting,
                "again" => {
                    all.start_again = true;
                    continue;
                }
                piece => text(piece),
            });
        }
        all
    }
}

fn step<const LINES: usize, const EVENTS: usize>(
    lines: [&str; LINES],
    events: [Event; EVENTS],
) -> Step {
    Step {
        lines: lines.map(ToOwned::to_owned).into(),
        events: events.into(),
        ..Step::default()
    }
}

fn reaction<const LINES: usize, const EVENTS: usize>(
    lines: [&str; LINES],
    events: [Event; EVENTS],
) -> Reaction {
    let Step { lines, events, .. } = step(lines, events);
    Reaction {
        lines,
        events,
        ..Reaction::default()
    }
}

fn missed() -> Event {
    Event::Failed(
        "Codex has not got every message.\n\
         Send a message to start Codex again. It then gets everything that it has missed."
            .to_owned(),
    )
}

fn ready() -> Event {
    let session = "s1".to_owned();
    Event::Ready { session }
}

fn message(text: &str) -> Message {
    message_with(text, &[])
}

/// A message with files that have these names. What ends in `.png` is a picture.
fn message_with(text: &str, names: &[&str]) -> Message {
    Message {
        id: MessageId(String::new()),
        text: text.to_owned(),
        attachments: names.iter().map(|name| attachment(name)).collect(),
    }
}

fn attachment(name: &str) -> Attachment {
    let kind = if name.ends_with(".png") {
        AttachmentKind::Picture
    } else {
        AttachmentKind::File
    };
    Attachment {
        id: name.to_owned(),
        kind,
        name: name.to_owned(),
        path: Some(format!("/{name}")),
        size: Some(1),
        modified: None,
        copy: None,
    }
}

fn failed() -> Event {
    Event::Failed("out of credit".to_owned())
}

fn text(piece: &str) -> Event {
    Event::Text(piece.to_owned())
}

fn taken(through: u64) -> Event {
    Event::Taken { through }
}

fn blocked(messages: RangeInclusive<u64>) -> Event {
    Event::Blocked {
        first: *messages.start(),
        through: *messages.end(),
        reason: "it has a password".to_owned(),
    }
}

fn begun_with<const WHILE_WORKING: bool, const LONGEST: usize>(
    messages: Vec<(u64, Message)>,
) -> Delivery<Small<WHILE_WORKING, LONGEST>> {
    let files = Files::new(Path::new("/c").into(), [].into());
    Delivery::new(Small::default(), Unread { messages, files })
}

/// An agent that has not got these messages yet. They have the numbers from 1 on.
fn begun<const WHILE_WORKING: bool>(texts: &[&str]) -> Delivery<Small<WHILE_WORKING>> {
    let messages = texts.iter().map(|text| message(text));
    begun_with((1..).zip(messages).collect())
}

/// An agent that has got this message, which is number 1.
fn asked<const WHILE_WORKING: bool>(message: &str) -> Delivery<Small<WHILE_WORKING>> {
    let mut delivery = begun(&[message]);
    assert_eq!(
        delivery.receive("ready"),
        reaction([message], [ready()]),
        "{message}"
    );
    delivery
}

#[test]
fn messages_wait_until_the_agent_is_ready() {
    let mut delivery = begun::<true>(&["a"]);
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
        model: None,
    };
    assert_eq!(delivery.start(&setup), reaction(["hello"], []));
    assert_eq!(delivery.message(2, message("b")), Reaction::default());

    assert_eq!(delivery.receive("ready"), reaction(["a\n\nb"], [ready()]));
    assert_eq!(delivery.receive("taken"), reaction([], [taken(2)]));
}

#[test]
fn an_agent_that_takes_messages_while_it_works_gets_them_at_once() {
    let mut delivery = asked::<true>("a");

    assert_eq!(delivery.message(2, message("b")), reaction(["b"], []));

    assert_eq!(delivery.receive("taken"), reaction([], [taken(1)]));
    assert_eq!(delivery.receive("taken"), reaction([], [taken(2)]));
    assert_eq!(
        delivery.receive("x, waiting"),
        reaction([], [text("x"), Event::Waiting])
    );
}

#[test]
fn another_agent_gets_them_at_the_end_of_its_turn() {
    let mut delivery = asked::<false>("a");
    assert_eq!(delivery.message(2, message("b")), Reaction::default());
    assert_eq!(
        delivery.receive("taken, x"),
        reaction([], [taken(1), text("x")])
    );

    // Nobody sees that it waits, because it goes on at once.
    assert_eq!(delivery.receive("waiting"), reaction(["b"], []));
    assert_eq!(
        delivery.receive("taken, waiting"),
        reaction([], [taken(2), Event::Waiting])
    );
    assert_eq!(delivery.message(3, message("c")), reaction(["c"], []));
}

#[test]
fn equal_messages_in_a_row_are_given_once() {
    let mut delivery = begun::<true>(&["a", "a", "b", "a"]);

    let given = delivery.receive("ready");

    assert_eq!(given, reaction(["a\n\nb\n\na"], [ready()]));
    assert_eq!(delivery.receive("taken"), reaction([], [taken(4)]));
}

#[test]
fn what_is_too_long_together_goes_into_the_next_text() {
    for (texts, lines) in [
        (["12345678", "abc"], &["12345678", "abc"][..]),
        (["1234567", "é"], &["1234567\n\né"]),
        (["1234567", "éé"], &["1234567", "éé"]),
        // The text of a message is never cut, even if the agent will refuse it.
        (["more than 10", "a"], &["more than 10", "a"]),
    ] {
        let mut delivery = begun::<true>(&texts);
        assert_eq!(delivery.receive("ready").lines, lines);
    }

    let mut delivery = begun::<false>(&["12345678", "abc"]);
    assert_eq!(delivery.receive("ready").lines, ["12345678"]);
    let next = delivery.receive("x, waiting");
    assert_eq!(next, reaction(["abc"], [text("x"), taken(1)]));
}

#[test]
fn an_agent_that_goes_on_by_itself_gets_a_message_after_that() {
    let mut delivery = asked::<false>("a");
    delivery.receive("taken, x, waiting");
    delivery.receive("y");

    assert_eq!(delivery.message(2, message("b")), Reaction::default());

    assert_eq!(delivery.receive("waiting"), reaction(["b"], []));
}

#[test]
fn a_turn_without_a_failure_has_taken_everything() {
    let mut delivery = asked::<true>("a");
    delivery.message(2, message("b"));

    let end = delivery.receive("x, waiting");
    assert_eq!(end, reaction([], [text("x"), taken(2), Event::Waiting]));

    // The agent has got over this error.
    delivery.message(3, message("c"));
    let end = delivery.receive("failed, x, waiting");
    let expected = [failed(), text("x"), taken(3), Event::Waiting];
    assert_eq!(end, reaction([], expected));

    // One text can have several messages.
    let mut delivery = begun::<true>(&["a", "b"]);
    delivery.receive("ready");
    let end = delivery.receive("x, waiting");
    assert_eq!(end, reaction([], [text("x"), taken(2), Event::Waiting]));
}

#[test]
fn an_error_counts_only_in_its_turn() {
    let mut delivery = asked::<true>("a");
    assert!(!delivery.receive("taken, x, failed, waiting").stop);
    delivery.message(2, message("b"));

    let end = delivery.receive("waiting");

    assert_eq!(end, reaction([], [taken(2), Event::Waiting]));
}

#[test]
fn an_agent_that_has_dropped_the_second_of_two_messages_has_to_go() {
    let mut delivery = asked::<true>("a");
    delivery.message(2, message("b"));

    let end = delivery.receive("taken, x, failed, waiting");

    let expected = [taken(1), text("x"), failed(), Event::Waiting];
    assert_eq!((end.events, end.stop), (expected.into(), true));
}

#[test]
fn an_agent_has_to_go_after_some_turns() {
    for (before, has_to_go) in [
        // It has never answered.
        (&["taken", "failed"][..], true),
        // It has not taken its message.
        (&["x", "failed"], true),
        // Its adapter says so, also after a good turn.
        (&["taken", "x", "again"], true),
        (&["taken", "x", "failed"], false),
        (&["taken", "failed", "x"], false),
        (&["taken", "x"], false),
        // This is no error of the agent.
        (&["blocked"], false),
        (&["blocked", "failed"], true),
    ] {
        let mut delivery = asked::<true>("a");
        for line in before {
            assert!(!delivery.receive(line).stop, "{before:?}");
        }

        let end = delivery.receive("waiting");

        assert_eq!(
            (end.events, end.stop),
            (vec![Event::Waiting], has_to_go),
            "{before:?}"
        );
    }
}

/// The list says "Finished" about a session whose turn has ended without an error at last.
#[test]
fn a_turn_does_not_end_well_if_the_agent_misses_a_message() {
    for (before, second, after, is_said) in [
        // The agent goes on with its work after it has refused the second message.
        (&["taken"][..], "b", &["failed, again", "x"][..], true),
        // The second message comes after the error, and is the last word in the conversation.
        (&["taken", "x", "failed, again"], "b", &[], true),
        (&["taken", "x", "failed, again"], "", &["y"], false),
        // Everybody can read what has happened.
        (&["taken"], "b", &["x", "failed, again"], false),
        (&["failed"], "", &[], false),
    ] {
        let mut delivery = asked::<true>("a");
        for line in before {
            delivery.receive(line);
        }
        if !second.is_empty() {
            delivery.message(2, message(second));
        }
        for line in after {
            delivery.receive(line);
        }

        let end = delivery.receive("waiting");

        let said = is_said.then(missed);
        let expected: Vec<_> = said.into_iter().chain([Event::Waiting]).collect();
        assert_eq!((end.events, end.stop), (expected, true), "{before:?}");
    }
}

#[test]
fn an_agent_gets_the_message_after_a_blocked_one_at_once() {
    let mut delivery = asked::<false>("a");
    delivery.message(2, message("b"));

    let next = delivery.receive("blocked, waiting");

    assert_eq!(next, reaction(["b"], [blocked(1..=1)]));
    let end = delivery.receive("taken, x, waiting");
    assert_eq!(end, reaction([], [taken(2), text("x"), Event::Waiting]));
}

#[test]
fn an_adapter_knows_every_message_of_a_text() {
    let mut delivery = begun::<true>(&["a", "a", "b"]);
    delivery.receive("ready");
    delivery.message(4, message("c"));

    let next = delivery.receive("blocked, blocked");

    assert_eq!(next, reaction([], [blocked(1..=3), blocked(4..=4)]));
}

/// The database keeps such an event, so a wrong one would hide messages from the agent for good.
#[test]
fn an_adapter_is_believed_only_about_open_texts() {
    for (reports, wrong, is_missing) in [
        // The agent never got this one.
        (vec![], taken(4), true),
        // A text is named by its last message.
        (vec![], taken(1), true),
        (vec![], blocked(1..=1), true),
        // Nobody has told what became of the text before it.
        (vec![], blocked(3..=3), true),
        // This was told already.
        (vec![taken(2)], taken(2), true),
        (vec![taken(3)], taken(2), false),
        (vec![blocked(1..=2)], blocked(1..=2), true),
    ] {
        let mut delivery = begun::<true>(&["a", "b"]);
        delivery.receive("ready");
        delivery.message(3, message("c"));
        for report in reports {
            let expected = reaction([], [report.clone()]);
            assert_eq!(delivery.react(step([], [report])), expected);
        }

        let told = delivery.react(step([], [wrong.clone()]));

        let [Event::Failed(reason)] = &told.events[..] else {
            panic!("{wrong:?} became {told:?}");
        };
        assert!(reason.starts_with("EvoMix has lost track of what Codex knows.\n"));
        // The next start brings it everything that nobody has told of.
        let end = delivery.receive("x, waiting");
        let mut expected = vec![text("x"), missed(), Event::Waiting];
        expected.retain(|event| is_missing || *event != missed());
        assert_eq!((end.events, end.stop), (expected, true));
    }
}

/// The agent would have to go because of such a message, which would then wait for the next one.
#[test]
fn a_message_waits_while_a_turn_fails() {
    let mut delivery = asked::<true>("a");
    delivery.receive("taken, x, failed");
    assert_eq!(delivery.message(2, message("b")), Reaction::default());
    assert_eq!(delivery.receive("waiting"), reaction(["b"], []));

    delivery.receive("failed");
    assert_eq!(delivery.message(3, message("c")), Reaction::default());
    assert_eq!(delivery.receive("y"), reaction(["c"], [text("y")]));

    // Between two turns, nothing else would bring it to the agent.
    delivery.receive("waiting, failed");
    assert_eq!(delivery.message(4, message("d")), reaction(["d"], []));
}

#[test]
fn an_agent_without_a_session_has_to_go() {
    let mut delivery = begun::<true>(&["a"]);

    let lost = delivery.receive("failed, waiting");

    assert_eq!(lost.events, [failed(), Event::Waiting]);
    assert!(lost.stop);
}

/// Without a turn, too, nobody would know why nothing happens.
#[test]
fn an_agent_does_not_go_silently_while_a_message_waits() {
    let mut delivery = begun::<true>(&["a"]);

    let end = delivery.receive("again");

    assert_eq!(
        (end.events, end.stop),
        (vec![missed(), Event::Waiting], true)
    );
}

/// It would never wait again, so the next message would wait for good.
#[test]
fn an_agent_that_waits_and_has_to_be_started_again_goes_at_once() {
    let again = Step {
        start_again: true,
        ..Step::default()
    };
    for last in [again, step([], [taken(1)])] {
        let mut delivery = asked::<true>("a");
        assert!(!delivery.receive("taken, x, waiting").stop);

        assert!(delivery.react(last).stop);
    }
}

#[test]
fn an_agent_that_has_to_be_started_again_gets_nothing_more() {
    let mut delivery = asked::<true>("a");
    delivery.receive("failed, again");
    assert_eq!(delivery.message(2, message("b")), Reaction::default());

    let end = delivery.receive("waiting");

    assert_eq!(
        (end.lines, end.events),
        (vec![], vec![missed(), Event::Waiting])
    );
    assert!(end.stop);
    assert_eq!(delivery.message(3, message("c")), Reaction::default());
}
