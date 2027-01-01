//! A recorded session, played twice. The lines were written by hand from the schema, not captured
//! from Claude Code, so that the same input always comes out the same way.

use evomix_host::Event;
use serde_json::Value;

use crate::TestResult;
use crate::talk::{Talk, finished, started, text};

enum Entry {
    /// A text that the host gives the bridge.
    Send(&'static str),
    /// A line that Claude Code writes.
    Line(&'static str),
}

const RECORDING: &[Entry] = &[
    Entry::Line(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}"#),
    Entry::Line(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}"#),
    Entry::Send("Look at the files"),
    Entry::Line(
        r#"{"jsonrpc":"2.0","method":"_evomix/message_taken","params":{"sessionId":"s1"}}"#,
    ),
    Entry::Line(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","messageId":"m1","content":{"type":"text","text":"Let me look."}}}}"#,
    ),
    Entry::Line(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"t1","title":"List","name":"Bash","kind":"execute","status":"pending","rawInput":{"command":"ls"}}}}"#,
    ),
    Entry::Line(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"a.txt"}}]}}}"#,
    ),
    Entry::Line(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","messageId":"m2","content":{"type":"text","text":"Done."}}}}"#,
    ),
    Entry::Line(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#),
];

/// The lines that the bridge wrote, and the events that it reported.
type Played = (Vec<Value>, Vec<Event>);

fn play() -> TestResult<Played> {
    let mut talk = Talk::start(None, Some("example-model"));
    let mut lines = talk.take_lines()?;
    for entry in RECORDING {
        match entry {
            Entry::Send(words) => talk.send(words),
            Entry::Line(line) => talk.receive(line),
        }
        lines.extend(talk.take_lines()?);
    }
    Ok((lines, talk.take_events()))
}

#[test]
fn the_recorded_session_gives_the_same_lines_and_events_on_every_run() -> TestResult {
    let first = play()?;
    assert_eq!(first, play()?);
    let expected = [
        Event::Ready {
            session: "s1".to_owned(),
        },
        Event::Taken { through: 1 },
        text("Let me look."),
        started("t1", "Bash", r#"{"command":"ls"}"#),
        finished("t1", "a.txt", false),
        text("Done."),
        Event::Waiting,
    ];
    assert_eq!(first.1, expected);
    Ok(())
}
