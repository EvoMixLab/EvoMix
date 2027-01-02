//! What Claude Code asks a person, and the line that each answer becomes.

mod actions;
mod answers;
mod files;
mod grants;
mod withdrawn;

use evomix_host::Event;
use evomix_protocol::{About, Action, Approval, Detail, Refusals, Request};
use serde_json::{Value, json};

use crate::TestResult;
use crate::talk::{Talk, failed, ready};

/// How EvoMix calls the request `p1`.
const ID: &str = "\"p1\"";
const DECLINED: &str = "EvoMix cannot ask the person yet, so it declined this.";
const NOT_SHOWN: &str = "EvoMix could not show this to the person, so it declined this.";
const UNREADABLE: &str = "Claude Code asked for permission in a way that EvoMix cannot read.\n\
    If it happens again, update EvoMix.\n";

/// What the server sends when Claude Code wants to use this tool. It works in `/work/client`. Without a
/// link on the way, a file is where its path says.
fn permission(tool: &str, input: Value) -> Value {
    let reads = (tool == "Read").then(|| input["file_path"].clone());
    let tool_call = json!({"toolCallId": "t1", "title": "x", "kind": "other", "status": "pending",
        "rawInput": input});
    let options = json!([
        {"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"},
        {"optionId": "reject-once", "name": "Reject", "kind": "reject_once"},
        {"optionId": "reject-with-reason", "name": "Reject with a reason", "kind": "reject_once"},
        {"optionId": "reject-and-stop", "name": "Reject and stop", "kind": "reject_once"},
    ]);
    let meta = json!({"evomix/tool": tool, "evomix/cwd": "/work/client", "evomix/reads": reads});
    let params =
        json!({"sessionId": "s1", "toolCall": tool_call, "options": options, "_meta": meta});
    json!({"jsonrpc": "2.0", "id": "p1", "method": "session/request_permission", "params": params})
}

/// The same request with one more option, which gives Claude Code this until the session ends.
fn offering(mut request: Value, option: &str, suggestion: Value) -> Value {
    let option = json!({"optionId": option, "name": "x", "kind": "allow_always",
        "_meta": {"evomix/suggestion": suggestion}});
    if let Some(options) = request["params"]["options"].as_array_mut() {
        options.insert(options.len() - 3, option);
    }
    request
}

/// The suggestion for all changes to files.
fn edits() -> Value {
    json!([{"type": "setMode", "mode": "acceptEdits", "destination": "session"}])
}

/// The suggestion for these folders.
fn folders(paths: &[&str]) -> Value {
    json!([{"type": "addDirectories", "directories": paths, "destination": "session"}])
}

/// The same request from a subagent, which cannot end the turn.
fn from_subagent(mut request: Value) -> Value {
    let params = &mut request["params"];
    params["_meta"]["evomix/subagent"] = json!({"id": "a1", "type": "Explore"});
    if let Some(options) = params["options"].as_array_mut() {
        options.pop();
    }
    request
}

/// The same request with another number.
fn numbered(mut request: Value, id: &str) -> Value {
    request["id"] = json!(id);
    request
}

/// A question that only the terminal shows.
fn terminal_question() -> Value {
    let tool_call = json!({"toolCallId": "call_1", "kind": "other", "status": "pending",
        "title": "Claude Code asks something in its terminal"});
    let options = json!([{"optionId": "stop", "name": "Stop", "kind": "reject_once"}]);
    let meta = json!({"evomix/terminalQuestion": true});
    let params =
        json!({"sessionId": "s1", "toolCall": tool_call, "options": options, "_meta": meta});
    json!({"jsonrpc": "2.0", "id": "p1", "method": "session/request_permission", "params": params})
}

fn bash(command: &str) -> Value {
    permission("Bash", json!({ "command": command }))
}

/// The answer to the request with this number.
fn answered(id: &str, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn cancelled(id: &str) -> Value {
    answered(id, json!({"outcome": {"outcome": "cancelled"}}))
}

fn detail(name: &str, value: &str) -> Detail {
    Detail {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

fn approval(action: Action, details: Vec<Detail>) -> Approval {
    Approval {
        action,
        details,
        grants: Vec::new(),
        only_subagent: false,
    }
}

/// A request of Claude Code itself that no reported tool call waits for.
fn request(approval: Approval) -> Request {
    Request {
        subagent: None,
        call: None,
        reason: None,
        refusals: Refusals {
            ends_turn: true,
            goes_on: true,
            with_reason: true,
        },
        about: About::Approval(approval),
    }
}

fn asked(request: Request) -> Event {
    Event::Asked {
        id: ID.to_owned(),
        request: Box::new(request),
    }
}

/// What the person sees of this request of the server.
fn shown(request: Value) -> TestResult<Request> {
    let mut talk = ready()?;
    talk.receive(request);
    assert!(talk.take_lines()?.is_empty(), "nobody has decided yet");
    only_request(&mut talk)
}

/// The only thing that Claude Code has asked.
fn only_request(talk: &mut Talk) -> TestResult<Request> {
    match talk.take_events().as_slice() {
        [Event::Asked { id, request }] if id == ID => Ok((**request).clone()),
        events => Err(format!("one request, not {events:?}").into()),
    }
}

fn shown_approval(request: Value) -> TestResult<Approval> {
    match shown(request)?.about {
        About::Approval(approval) => Ok(approval),
        other => Err(format!("something to allow, not {other:?}").into()),
    }
}

/// Claude Code goes on without an answer of a person, and the conversation says why.
fn assert_declined(request: Value, reason: &str, said: &str) -> TestResult {
    let mut talk = ready()?;
    talk.receive(request);
    let result = json!({"outcome": {"outcome": "selected", "optionId": "reject-with-reason"},
        "_meta": {"evomix/reason": reason}});
    assert_eq!(talk.take_lines()?, [answered("p1", result)]);
    assert_eq!(talk.take_events(), [failed(said)]);
    Ok(())
}

#[test]
fn a_question_with_choices_is_declined() -> TestResult {
    let mut request = permission("AskUserQuestion", json!({"questions": []}));
    request["params"]["toolCall"]["title"] = json!("AskUserQuestion");
    request["params"]["options"] = json!([
        {"optionId": "choice:0", "name": "Blue", "kind": "allow_once"},
        {"optionId": "reject-once", "name": "Reject", "kind": "reject_once"},
        {"optionId": "reject-with-reason", "name": "Reject with a reason", "kind": "reject_once"},
    ]);
    let said = "Claude Code asked to use AskUserQuestion, which needs your approval. \
        EvoMix cannot ask you yet, so it declined.";
    assert_declined(request, DECLINED, said)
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
    let mut request = bash("ls");
    request["params"]["options"] =
        json!([{"optionId": "x", "name": "x", "kind": "allow_everything"}]);
    talk.receive(request);
    assert_eq!(talk.take_lines()?, [cancelled("p1")]);
    let events = talk.take_events();
    let [Event::Failed(reason)] = events.as_slice() else {
        panic!("one failure, not {events:?}");
    };
    assert!(reason.starts_with(UNREADABLE), "{reason}");
    Ok(())
}

#[test]
fn a_request_without_what_it_is_about_is_declined() -> TestResult {
    let cases = [
        ("Bash", json!({}), "command"),
        ("Write", json!({"content": "a"}), "file_path"),
        ("Write", json!({"file_path": "/work/a"}), "content"),
        (
            "Edit",
            json!({"file_path": "/work/a", "new_string": "b"}),
            "old_string",
        ),
        (
            "Edit",
            json!({"file_path": "/work/a", "old_string": "a"}),
            "new_string",
        ),
        ("NotebookEdit", json!({"new_source": "a"}), "notebook_path"),
        (
            "NotebookEdit",
            json!({"notebook_path": "/work/a"}),
            "new_source",
        ),
        ("Read", json!({}), "file_path"),
        ("WebFetch", json!({"prompt": "x"}), "url"),
        ("ExitPlanMode", json!({}), "plan"),
    ];
    for (tool, input, missing) in cases {
        let said = format!(
            "Claude Code asked without saying what it wants to do.\nEvoMix refused it.\n\
             The request has no `{missing}`."
        );
        assert_declined(permission(tool, input), NOT_SHOWN, &said)?;
    }
    Ok(())
}

/// Otherwise the person would see the wrong folder.
#[test]
fn a_command_without_its_folder_is_declined() -> TestResult {
    let said = "Claude Code asked without saying what it wants to do.\nEvoMix refused it.\n\
        The request has no `cwd`.";
    for tool in ["Bash", "Monitor"] {
        let mut request = permission(tool, json!({"command": "rm -rf build"}));
        request["params"]["_meta"] = json!({ "evomix/tool": tool });
        assert_declined(request, NOT_SHOWN, said)?;
    }
    Ok(())
}

/// Otherwise the person would not know that it is a link, or where it leads. Claude Code always names the
/// whole path of a file that it wants to change.
#[test]
fn a_request_for_an_unknown_place_is_declined() -> TestResult {
    let write = |path: &str| json!({"file_path": path, "content": "a"});
    let cases = [
        ("Write", write("notes.txt"), "notes.txt"),
        ("Write", write(" /etc/hosts"), " /etc/hosts"),
        ("Write", write("/work/a\u{feff}"), "/work/a\u{feff}"),
        (
            "Edit",
            json!({"file_path": "/work/b/../a", "old_string": "a", "new_string": "b"}),
            "/work/b/../a",
        ),
        (
            "NotebookEdit",
            json!({"notebook_path": "a.ipynb", "new_source": "a"}),
            "a.ipynb",
        ),
        ("Read", json!({"file_path": "/work/lost"}), "/work/lost"),
        ("Grep", json!({"pattern": "a", "path": "lost"}), "lost"),
        ("Glob", json!({"pattern": "*.txt"}), "/work/client"),
        (
            "Glob",
            json!({"pattern": "/work/lost/*.txt", "path": "src"}),
            "/work/lost/*.txt",
        ),
    ];
    for (tool, input, named) in cases {
        let said = format!(
            "Claude Code asked for something that EvoMix cannot show.\nEvoMix refused it.\n\
             It is not clear where {named} leads."
        );
        let mut request = permission(tool, input);
        request["params"]["_meta"]["evomix/reads"] = Value::Null;
        assert_declined(request, NOT_SHOWN, &said)?;
    }
    Ok(())
}

#[test]
fn a_request_that_is_too_big_to_show_is_declined() -> TestResult {
    let input = json!({"file_path": "/work/a", "content": "a\n".repeat(9 << 20)});
    let said = "Claude Code asked for something that is too big to show.\nEvoMix refused it.";
    assert_declined(permission("Write", input), NOT_SHOWN, said)
}
