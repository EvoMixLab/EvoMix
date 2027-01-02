//! Messages whose files somebody has to look at first.

use super::*;
use crate::AttachmentKind;

/// What the agent gets for an attachment with this name.
fn part(name: &str) -> Part {
    let path = format!("/{name}");
    match attachment(name).kind {
        AttachmentKind::Picture => Part::Picture(path),
        _ => Part::File(path),
    }
}

/// Somebody has to look at these files, with a list for each message.
pub fn looks<const EVENTS: usize>(names: &[&[&str]], events: [Event; EVENTS]) -> Reaction {
    let list = |names: &&[&str]| names.iter().map(|name| attachment(name)).collect();
    Reaction {
        wanted: names.iter().map(list).collect(),
        ..reaction([], events)
    }
}

/// What somebody finds who looks at these files.
pub fn found(names: &[&[&str]]) -> Vec<Vec<Part>> {
    let list = |names: &&[&str]| names.iter().map(|name| part(name)).collect();
    names.iter().map(list).collect()
}

#[test]
fn the_files_are_looked_up_when_the_agent_takes_the_text() {
    let mut delivery = asked::<false>("a");
    let next = message_with("b", &["f"]);
    assert_eq!(delivery.message(2, next), Reaction::default());
    let events = [taken(1), text("x")];
    assert_eq!(delivery.receive("taken, x"), reaction([], events));

    // Nobody sees that it waits, because it goes on as soon as the file is known.
    assert_eq!(delivery.receive("waiting"), looks(&[&["f"]], []));

    let given = delivery.found(found(&[&["f"]]));
    assert_eq!(given, reaction(["file /f", "b"], []));
    let end = delivery.receive("taken, waiting");
    assert_eq!(end, reaction([], [taken(2), Event::Waiting]));
}

fn assert_that_nothing_overtakes_a_file<const WHILE_WORKING: bool>(given: Reaction) {
    let mut delivery = asked::<WHILE_WORKING>("a");
    delivery.receive("taken, x, waiting");
    let next = message_with("b", &["f"]);
    assert_eq!(delivery.message(2, next), looks(&[&["f"]], []));

    assert_eq!(delivery.message(3, message("c")), Reaction::default());
    // The agent does something by itself.
    let end = delivery.receive("y, waiting");
    assert_eq!(end, reaction([], [text("y")]));

    assert_eq!(delivery.found(found(&[&["f"]])), given);
    let end = delivery.receive("taken, z, waiting");
    assert_eq!(end.events[..2], [taken(2), text("z")]);
}

#[test]
fn nothing_overtakes_a_message_whose_files_are_looked_up() {
    assert_that_nothing_overtakes_a_file::<true>(reaction(["file /f", "b", "c"], []));
    assert_that_nothing_overtakes_a_file::<false>(reaction(["file /f", "b"], []));
}

#[test]
fn an_agent_that_fails_meanwhile_gets_the_files_later() {
    let mut delivery = asked::<true>("a");
    let next = message_with("b", &["f"]);
    assert_eq!(delivery.message(2, next), looks(&[&["f"]], []));
    delivery.receive("taken, x, failed");

    let given = delivery.found(found(&[&["f"]]));

    assert_eq!(given, Reaction::default());
    assert_eq!(delivery.receive("waiting"), looks(&[&["f"]], []));
    let given = delivery.found(found(&[&["f"]]));
    assert_eq!(given, reaction(["file /f", "b"], []));
}

#[test]
fn an_agent_that_works_by_itself_meanwhile_gets_the_files_after_that() {
    let mut delivery = asked::<false>("a");
    delivery.receive("taken, x, waiting");
    delivery.message(2, message_with("b", &["f"]));
    delivery.receive("y");

    let given = delivery.found(found(&[&["f"]]));

    assert_eq!(given, Reaction::default());
    assert_eq!(delivery.receive("waiting"), looks(&[&["f"]], []));
}

#[test]
fn an_agent_that_has_to_go_meanwhile_gets_no_files() {
    let mut delivery = asked::<true>("a");
    delivery.message(2, message_with("b", &["f"]));
    delivery.receive("taken, x, again");

    let given = delivery.found(found(&[&["f"]]));

    assert_eq!(given, Reaction::default());
    let end = delivery.receive("waiting");
    assert_eq!((end.wanted, end.stop), (vec![], true));
}

#[test]
fn messages_with_files_go_together() {
    let messages = [
        message_with("a", &["f", "p.png"]),
        message("b"),
        message_with("", &["q.png"]),
        message("c"),
        message("d"),
    ];
    let mut delivery = begun_with::<true, 100>((1..).zip(messages).collect());

    let names = &[&["f", "p.png"][..], &[], &["q.png"], &[], &[]];
    assert_eq!(delivery.receive("ready"), looks(names, [ready()]));

    // Whoever looks puts the pictures first.
    let given = delivery.found(found(&[&["p.png", "f"], &[], &["q.png"], &[], &[]]));
    let lines = [
        "picture /p.png",
        "file /f",
        "a\n\nb",
        "picture /q.png",
        "c\n\nd",
    ];
    assert_eq!(given, reaction(lines, []));
    assert_eq!(delivery.receive("taken"), reaction([], [taken(5)]));
}

#[test]
fn equal_messages_need_equal_attachments() {
    let messages = [&["f"][..], &["f"], &["g"], &[], &[]].map(|names| message_with("a", names));
    let mut delivery = begun_with::<true, 100>((1..).zip(messages).collect());

    let names = &[&["f"][..], &["g"], &[]];
    assert_eq!(delivery.receive("ready"), looks(names, [ready()]));

    let given = delivery.found(found(names));
    let lines = ["file /f", "a", "file /g", "a\n\na"];
    assert_eq!(given, reaction(lines, []));
    assert_eq!(delivery.receive("taken"), reaction([], [taken(5)]));
}

#[test]
fn what_is_too_much_together_goes_into_the_next_text() {
    let names: Vec<_> = (0..51).map(|number| number.to_string()).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let pictures = |bytes| {
        let mut message = message_with("", &["p.png"]);
        message.attachments[0].size = Some(bytes);
        message
    };
    for (second, third, fits) in [
        (
            message_with("", &names[..49]),
            message_with("", &names[50..]),
            true,
        ),
        (
            message_with("", &names[..50]),
            message_with("", &names[50..]),
            false,
        ),
        (pictures(60_000_000), pictures(40_000_000), true),
        (pictures(60_000_000), pictures(40_000_001), false),
        // Only pictures count.
        (pictures(100_000_000), message_with("", &["f"]), true),
    ] {
        let mut delivery = begun_with::<true, 1_000>(vec![(1, second), (2, third)]);

        let looked_up = delivery.receive("ready").wanted.len();

        assert_eq!(looked_up, if fits { 2 } else { 1 });
    }
}

/// The path of a file stands in the text, with a line break and perhaps a slash behind it.
#[test]
fn paths_take_room_in_the_text() {
    for (last, fits) in [("1234", true), ("12345", false)] {
        let messages = vec![(1, message_with("a", &["f"])), (2, message(last))];
        // "/f\na\n\n1234" is the longest text that fits, and "12345" makes it one character longer.
        let mut delivery = begun_with::<true, 10>(messages);

        let looked_up = delivery.receive("ready").wanted.len();

        assert_eq!(looked_up == 2, fits, "{last}");
    }
}
