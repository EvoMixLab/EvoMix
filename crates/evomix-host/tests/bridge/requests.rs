//! What Claude Code asks EvoMix. Nobody can be asked yet, so every question is declined or stopped,
//! and Claude Code is answered at once.

use evomix_host::Event;
use serde_json::{Value, json};

use crate::TestResult;
use crate::talk::{failed, ready};

const DECLINED: &str = "EvoMix cannot ask the person yet, so it declined this.";
const ASKED: &str = "Claude Code asked to run rm -rf /tmp/x, which needs your approval. \
    EvoMix cannot ask you yet, so it declined.";
const UNREADABLE: &str = "Claude Code asked for permission in a way that EvoMix cannot read.\n\
    If it happens again, update EvoMix.\n";

/// A permission to run one command, with these options.
fn permission(options: Value, meta: Value) -> Value {
    let tool_call = json!({"toolCallId": "t1", "title": "rm -rf /tmp/x", "kind": "execute",
        "status": "pending", "rawInput": {"command": "rm -rf /tmp/x"}});
    let params =
        json!({"sessionId": "s1", "toolCall": tool_call, "options": options, "_meta": meta});
    json!({"jsonrpc": "2.0", "id": "p1", "method": "session/request_permission", "params": params})
}

/// The answer to the permission of `p1`.
fn answered(result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": "p1", "result": result})
}

#[test]
fn a_permission_is_declined_with_a_reason_at_once_while_a_prompt_waits() -> TestResult {
    let mut talk = ready()?;
    talk.send("hello");
    talk.take_lines()?;
    let options = json!([
        {"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"},
        {"optionId": "reject-once", "name": "Reject", "kind": "reject_once"},
        {"optionId": "reject-with-reason", "name": "Reject with a reason", "kind": "reject_once"},
    ]);
    talk.receive(permission(options, Value::Null));
    let result = json!({"outcome": {"outcome": "selected", "optionId": "reject-with-reason"},
        "_meta": {"evomix/reason": DECLINED}});
    assert_eq!(talk.take_lines()?, [answered(result)]);
    assert_eq!(talk.take_events(), [failed(ASKED)]);
    Ok(())
}

#[test]
fn without_the_reason_option_the_first_reject_once_is_selected() -> TestResult {
    let mut talk = ready()?;
    let options = json!([
        {"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"},
        {"optionId": "reject-once", "name": "Reject", "kind": "reject_once"},
    ]);
    talk.receive(permission(options, Value::Null));
    let result = json!({"outcome": {"outcome": "selected", "optionId": "reject-once"}});
    assert_eq!(talk.take_lines()?, [answered(result)]);
    Ok(())
}

#[test]
fn without_a_rejection_the_permission_is_cancelled() -> TestResult {
    let mut talk = ready()?;
    let options = json!([{"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"}]);
    talk.receive(permission(options, Value::Null));
    let result = json!({"outcome": {"outcome": "cancelled"}});
    assert_eq!(talk.take_lines()?, [answered(result)]);
    Ok(())
}

#[test]
fn a_question_of_the_terminal_selects_stop_and_says_that_it_is_in_the_terminal() -> TestResult {
    let mut talk = ready()?;
    let tool_call = json!({"toolCallId": "call_1", "kind": "other", "status": "pending",
        "title": "Claude Code asks something in its terminal"});
    let options = json!([{"optionId": "stop", "name": "Stop", "kind": "reject_once"}]);
    let meta = json!({"evomix/terminalQuestion": true});
    let params =
        json!({"sessionId": "s1", "toolCall": tool_call, "options": options, "_meta": meta});
    let request = json!({"jsonrpc": "2.0", "id": "q1", "method": "session/request_permission",
        "params": params});
    talk.receive(request);
    let result = json!({"outcome": {"outcome": "selected", "optionId": "stop"}});
    let answer = json!({"jsonrpc": "2.0", "id": "q1", "result": result});
    assert_eq!(talk.take_lines()?, [answer]);
    let reason = "Claude Code asks something in its terminal, and EvoMix cannot show it yet.\n\
        Answer it in the terminal.";
    assert_eq!(talk.take_events(), [failed(reason)]);
    Ok(())
}

#[test]
fn another_request_is_refused_with_its_code_and_reported() -> TestResult {
    let mut talk = ready()?;
    let request = json!({"jsonrpc": "2.0", "id": 9, "method": "fs/read_text_file",
        "params": {"sessionId": "s1", "path": "/work/a"}});
    talk.receive(request);
    let refusal = json!({"jsonrpc": "2.0", "id": 9, "error": {
        "code": -32601, "message": "EvoMix cannot answer this yet",
    }});
    assert_eq!(talk.take_lines()?, [refusal]);
    let reason = "Claude Code asked for fs/read_text_file, which EvoMix cannot answer yet.";
    assert_eq!(talk.take_events(), [failed(reason)]);
    Ok(())
}

#[test]
fn a_permission_that_cannot_be_read_is_cancelled_and_reported() -> TestResult {
    let mut talk = ready()?;
    let options = json!([{"optionId": "x", "name": "x", "kind": "allow_everything"}]);
    talk.receive(permission(options, Value::Null));
    assert_eq!(
        talk.take_lines()?,
        [answered(json!({"outcome": {"outcome": "cancelled"}}))]
    );
    let events = talk.take_events();
    let [Event::Failed(reason)] = events.as_slice() else {
        panic!("one failure, not {events:?}");
    };
    assert!(reason.starts_with(UNREADABLE), "{reason}");
    Ok(())
}
