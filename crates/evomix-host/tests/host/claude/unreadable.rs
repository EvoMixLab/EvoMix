//! Lines that EvoMix cannot read as they are.

use evomix_host::{Agent, Event};
use serde_json::json;

use super::turns::{USED, result};
use super::{SESSION, init, read, started};

#[test]
fn a_line_that_is_not_json_is_reported() {
    let mut agent = started();

    for line in ["Segmentation fault", r"C:\é", r"\", r"\u", r"\ud83"] {
        let events = agent.receive(line).events;

        let message = format!("Claude Code wrote a line that is not JSON: {line}");
        assert_eq!(events, [Event::Failed(message)]);
    }
    assert_eq!(agent.receive("").events, []);
}

#[test]
fn a_line_with_a_wrong_field_is_not_called_invalid_json() {
    let line = json!({"type": "result", "subtype": "success", "is_error": "no"}).to_string();

    let events = started().receive(&line).events;

    let [Event::Failed(message)] = events.as_slice() else {
        panic!("not one failure: {events:?}");
    };
    let start = "EvoMix cannot read a line from Claude Code (invalid type";
    assert!(message.starts_with(start), "{message}");
    assert!(message.ends_with(&line), "{message}");
}

/// Claude Code writes such lines when a text was cut in the middle of an emoji.
#[test]
fn half_a_character_is_replaced_and_the_line_is_read() {
    for (written, output) in [
        (r"party \ud83d", "party \u{fffd}"),
        (r"\ude00 é", "\u{fffd} é"),
        (r"\ude00\ud83d\ude00", "\u{fffd}😀"),
        (r"\ud83d\ud83d\ude00", "\u{fffd}😀"),
        (r"\uD83D\n\u0041", "\u{fffd}\nA"),
        (r"\ud83d \\ud83d", "\u{fffd} \\ud83d"),
    ] {
        let block = json!({"type": "tool_result", "tool_use_id": "t1", "content": "TEXT"});
        let line = json!({"type": "user", "message": {"content": [block]}}).to_string();

        let events = started().receive(&line.replace("TEXT", written)).events;

        let finished = Event::ToolFinished {
            id: "t1".to_owned(),
            output: output.to_owned(),
            failed: false,
        };
        assert_eq!(events, [finished], "{written}");
    }
}

#[test]
fn a_turn_whose_last_line_has_half_a_character_ends() {
    let mut agent = started();
    read(&mut agent, init(SESSION, "default"));
    let end = result("success", false, json!({"result": "TEXT"})).to_string();

    let events = agent.receive(&end.replace("TEXT", r"\ud83d")).events;

    assert_eq!(events, [USED, Event::Waiting]);
}

#[test]
fn a_very_long_line_that_cannot_be_read_is_cut_short() {
    let long = "é".repeat(100_000);
    // One that stops in the middle, and one with a wrong value, which the error repeats.
    for line in [
        format!(r#"{{"type":"result","result":"{long}"#),
        json!({"type": "result", "subtype": "success", "is_error": long}).to_string(),
    ] {
        let events = started().receive(&line).events;

        let [Event::Failed(message)] = events.as_slice() else {
            panic!("not one failure: {} events", events.len());
        };
        assert!(message.chars().count() <= 501, "{}", message.len());
        assert!(message.ends_with('…'), "{message}");
    }
}

#[test]
fn a_turn_whose_first_or_last_line_cannot_be_read_still_waits() {
    let lost_start = json!({"type": "system", "subtype": "init"});
    let lost_end = r#"{"type": "result", "is_error": "\ud83d"}"#;
    let end = json!({"type": "result", "subtype": "success", "is_error": false});
    let mut agent = started();

    read(&mut agent, init(SESSION, "default"));
    let events = agent.receive(lost_end).events;
    assert!(
        matches!(events[..], [Event::Failed(_), Event::Waiting]),
        "{events:?}"
    );

    read(&mut agent, lost_start);
    assert_eq!(read(&mut agent, end), [Event::Waiting]);

    // Outside a turn there is nothing to wait for.
    let events = agent.receive(lost_end).events;
    assert!(matches!(events[..], [Event::Failed(_)]), "{events:?}");
}
