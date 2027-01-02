//! How the messages of Codex become answers.

use evomix_host::Event;
use serde_json::json;

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{accept, end_turn, first_message, hook, item, note, notify, ready, text};

const APPROVAL: &str = r#"{"id":9,"method":"item/fileChange/requestApproval","params":{}}"#;

pub fn say(talk: &mut Talk, message: &str, piece: &str) {
    let params = json!({"threadId": "mine", "itemId": message, "delta": piece});
    notify(talk, "item/agentMessage/delta", params);
}

#[test]
fn a_second_message_of_codex_begins_with_an_empty_line() -> TestResult {
    let mut talk = ready()?;

    say(&mut talk, "message-1", "One");
    say(&mut talk, "message-1", ".");
    say(&mut talk, "message-2", "Two");
    say(&mut talk, "message-2", ".");
    let whole = json!({"type": "agentMessage", "id": "message-3", "text": "Three."});
    item(&mut talk, "item/completed", whole);

    let expected = ["One", ".", "\n\nTwo", ".", "\n\nThree."].map(text);
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

/// How Codex's second message begins when something has happened after its first one.
fn second_message(between: fn(&mut Talk)) -> TestResult<Vec<Event>> {
    let mut talk = ready()?;
    first_message(&mut talk);
    say(&mut talk, "message-1", "One.");
    between(&mut talk);
    talk.take_events();
    say(&mut talk, "message-2", "Two.");
    Ok(talk.take_events())
}

fn search(talk: &mut Talk, method: &str) {
    let call = json!({"type": "webSearch", "id": "call-1", "query": "rust"});
    item(talk, method, call);
}

#[test]
fn a_message_that_goes_on_with_an_answer_begins_with_an_empty_line() -> TestResult {
    let between: [fn(&mut Talk); 3] = [
        |talk| search(talk, "item/completed"),
        |talk| talk.send("two"),
        // Codex does not wait after this turn, because it still has a message.
        |talk| {
            talk.send("two");
            end_turn(talk, "turn-1");
        },
    ];
    for (case, between) in between.into_iter().enumerate() {
        assert_eq!(second_message(between)?, [text("\n\nTwo.")], "case {case}");
    }
    Ok(())
}

#[test]
fn a_message_that_begins_an_answer_has_no_empty_line() -> TestResult {
    let between: [fn(&mut Talk); 5] = [
        |talk| search(talk, "item/started"),
        |talk| talk.receive(APPROVAL),
        |talk| end_turn(talk, "turn-1"),
        // What Codex writes from here on answers the second message.
        |talk| {
            talk.send("two");
            note(talk, 2, "turn-1");
        },
        // Codex has left out the second message, and still has the third one.
        |talk| {
            talk.send("two");
            accept(talk, 4, "turn-1");
            hook(talk, "turn-1", "blocked", &json!([]));
            talk.send("three");
            end_turn(talk, "turn-1");
        },
    ];
    for (case, between) in between.into_iter().enumerate() {
        assert_eq!(second_message(between)?, [text("Two.")], "case {case}");
    }
    Ok(())
}
