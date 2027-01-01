//! What Claude Code shows of its answer: the text, and the kinds of update that EvoMix leaves out.

use evomix_host::Event;
use serde_json::json;

use crate::TestResult;
use crate::talk::{chunk, failed, ready, started, text, tool_call};

#[test]
fn the_pieces_of_a_message_are_text_and_a_new_message_begins_with_an_empty_line() -> TestResult {
    let mut talk = ready()?;
    talk.update(chunk(Some("m1"), "Hel"));
    talk.update(chunk(Some("m1"), "lo"));
    talk.update(chunk(Some("m2"), "Next"));
    assert_eq!(
        talk.take_events(),
        [text("Hel"), text("lo"), text("\n\nNext")]
    );
    Ok(())
}

#[test]
fn a_chunk_without_text_and_a_withdrawn_chunk_are_left_out() -> TestResult {
    let mut talk = ready()?;
    talk.update(chunk(Some("m1"), ""));
    let mut withdrawn = chunk(Some("m1"), "gone");
    withdrawn["_meta"] = json!({"evomix/withdrawn": true});
    talk.update(withdrawn);
    talk.update(chunk(Some("m1"), "kept"));
    assert_eq!(talk.take_events(), [text("kept")]);
    Ok(())
}

#[test]
fn a_text_without_the_identifier_of_its_message_is_a_failure() -> TestResult {
    let mut talk = ready()?;
    talk.update(chunk(None, "Hello"));
    let reason = "Claude Code sent a text without the identifier of its message.\n\
        If it happens again, update EvoMix.";
    assert_eq!(talk.take_events(), [failed(reason)]);
    Ok(())
}

#[test]
fn a_tool_call_ends_the_answer_so_that_the_next_message_starts_without_an_empty_line() -> TestResult
{
    let mut talk = ready()?;
    talk.update(chunk(Some("m1"), "Look"));
    talk.update(tool_call("t1", "Bash", json!({"command": "ls"})));
    talk.update(chunk(Some("m2"), "Done"));
    let events = [
        text("Look"),
        started("t1", "Bash", r#"{"command":"ls"}"#),
        text("Done"),
    ];
    assert_eq!(talk.take_events(), events);
    Ok(())
}

#[test]
fn other_kinds_of_update_and_updates_of_another_session_are_left_out() -> TestResult {
    let mut talk = ready()?;
    talk.update(json!({"sessionUpdate": "plan", "entries": []}));
    talk.update(json!({"sessionUpdate": "usage_update", "used": 1, "size": 9}));
    talk.update(
        json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "x"}}),
    );
    let other = json!({"sessionId": "other", "update": chunk(Some("m1"), "not ours")});
    talk.notify("session/update", other);
    talk.update(chunk(Some("m1"), "ours"));
    assert_eq!(talk.take_events(), [text("ours")]);
    Ok(())
}

#[test]
fn an_update_that_cannot_be_read_is_reported_with_what_is_wrong() -> TestResult {
    let mut talk = ready()?;
    talk.update(json!({"sessionUpdate": "tool_call", "title": "no id", "status": "pending"}));
    let events = talk.take_events();
    let [Event::Failed(reason)] = events.as_slice() else {
        panic!("one failure, not {events:?}");
    };
    assert!(
        reason.starts_with(
            "Claude Code sent an update that EvoMix cannot read.\n\
             If it happens again, update EvoMix.\n"
        ),
        "{reason}"
    );
    Ok(())
}
