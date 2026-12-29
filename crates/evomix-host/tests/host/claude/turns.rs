//! What Claude Code writes during a turn.

use std::path::PathBuf;

use evomix_host::{Agent, Event};
use serde_json::{Value, json};

use super::{SESSION, init, read, started};

pub fn stream(event: Value) -> Value {
    json!({"type": "stream_event", "event": event, "parent_tool_use_id": null})
}

pub fn message_start(id: &str) -> Value {
    stream(json!({"type": "message_start", "message": {"id": id}}))
}

pub fn piece(text: &str) -> Value {
    let delta = json!({"type": "text_delta", "text": text});
    stream(json!({"type": "content_block_delta", "index": 0, "delta": delta}))
}

pub fn assistant(id: &str, block: Value) -> Value {
    json!({"type": "assistant", "message": {"id": id, "content": [block]},
        "parent_tool_use_id": null})
}

fn tool_use(id: &str, tool: &str, input: &Value) -> Value {
    assistant(
        "m1",
        json!({"type": "tool_use", "id": id, "name": tool, "input": input}),
    )
}

fn tool_result(id: &str, content: Value, failed: bool) -> Value {
    let block = json!({"type": "tool_result", "tool_use_id": id,
        "content": content, "is_error": failed});
    json!({"type": "user", "message": {"role": "user", "content": [block]},
        "parent_tool_use_id": null})
}

/// What a model used since the last result, subagents included.
fn used(input: u64, cache_creation: u64, cache_read: u64, output: u64) -> Value {
    json!({"inputTokens": input, "cacheCreationInputTokens": cache_creation,
        "cacheReadInputTokens": cache_read, "outputTokens": output})
}

pub fn result(subtype: &str, is_error: bool, fields: Value) -> Value {
    let mut line = json!({"type": "result", "subtype": subtype, "is_error": is_error,
    "usage": {"input_tokens": 7, "output_tokens": 7},
    "model_usage_since_last_result": {
        "main": used(1, 10, 100, 3),
        "subagent": used(1, 90, 900, 1),
    }});
    if let (Some(line), Value::Object(fields)) = (line.as_object_mut(), fields) {
        line.extend(fields);
    }
    line
}

pub const USED: Event = Event::Usage {
    input_tokens: 1102,
    output_tokens: 4,
};

#[test]
fn the_answer_arrives_piece_by_piece_and_only_once() {
    let mut agent = started();
    let thinking = json!({"type": "content_block_delta", "index": 0,
        "delta": {"type": "thinking_delta", "thinking": "Hmm."}});

    assert_eq!(read(&mut agent, message_start("m1")), []);
    assert_eq!(read(&mut agent, stream(thinking)), []);
    assert_eq!(
        read(&mut agent, piece("Hel")),
        [Event::Text("Hel".to_owned())]
    );
    assert_eq!(
        read(&mut agent, piece("lo")),
        [Event::Text("lo".to_owned())]
    );
    let whole = json!({"type": "text", "text": "Hello"});
    assert_eq!(read(&mut agent, assistant("m1", whole)), []);
}

#[test]
fn text_that_was_not_streamed_is_passed_on() {
    let mut agent = started();
    read(&mut agent, message_start("m1"));

    let report = json!({"type": "text", "text": "## Context Usage"});
    let events = read(&mut agent, assistant("m2", report));

    assert_eq!(events, [Event::Text("## Context Usage".to_owned())]);
}

#[test]
fn a_subagent_is_followed_through_its_tools_only() {
    let mut agent = started();
    let by_subagent = |mut line: Value| {
        line["parent_tool_use_id"] = json!("t0");
        line
    };
    let prompt = json!({"type": "user", "message":
        {"role": "user", "content": [{"type": "text", "text": "Write sub.txt"}]}});
    let text = json!({"type": "text", "text": "subdone"});

    assert_eq!(read(&mut agent, by_subagent(message_start("s1"))), []);
    assert_eq!(read(&mut agent, by_subagent(piece("subdone"))), []);
    assert_eq!(read(&mut agent, by_subagent(assistant("s1", text))), []);
    assert_eq!(read(&mut agent, by_subagent(prompt)), []);
    let started = read(&mut agent, by_subagent(tool_use("t1", "Bash", &json!({}))));
    assert!(
        matches!(started[..], [Event::ToolStarted { .. }]),
        "{started:?}"
    );
}

#[test]
fn a_tool_call_starts_and_finishes() {
    let mut agent = started();
    let input = json!({"command": "ls"});

    let started = read(&mut agent, tool_use("t1", "Bash", &input));
    let finished = read(&mut agent, tool_result("t1", json!("a.txt"), false));

    let expected = Event::ToolStarted {
        id: "t1".to_owned(),
        tool: "Bash".to_owned(),
        input: input.to_string(),
    };
    assert_eq!(started, [expected]);
    let expected = Event::ToolFinished {
        id: "t1".to_owned(),
        output: "a.txt".to_owned(),
        failed: false,
    };
    assert_eq!(finished, [expected]);
}

#[test]
fn a_changed_file_is_reported_after_the_tool_has_finished() {
    let mut agent = started();

    for (tool, parameter) in [
        ("Write", "file_path"),
        ("Edit", "file_path"),
        ("NotebookEdit", "notebook_path"),
    ] {
        let path = format!("/work/project/{tool}");
        read(&mut agent, tool_use(tool, tool, &json!({parameter: path})));
        let events = read(&mut agent, tool_result(tool, json!("done"), false));

        let changed = Event::FileChanged {
            path: PathBuf::from(path),
        };
        assert_eq!(events.len(), 2, "{tool}: {events:?}");
        assert_eq!(events[1], changed);
    }
}

#[test]
fn the_tool_knows_best_which_file_it_changed() {
    let mut agent = started();

    for (tool, parameter, name) in [
        ("Write", "file_path", "filePath"),
        ("Edit", "file_path", "filePath"),
        ("NotebookEdit", "notebook_path", "notebook_path"),
    ] {
        let input = json!({parameter: "/work/project/asked"});
        read(&mut agent, tool_use(tool, tool, &input));
        let mut line = tool_result(tool, json!("done"), false);
        line["tool_use_result"] = json!({name: "/work/project/changed"});
        let events = read(&mut agent, line);

        let path = PathBuf::from("/work/project/changed");
        assert_eq!(events.last(), Some(&Event::FileChanged { path }), "{tool}");
    }
}

#[test]
fn a_tool_call_that_failed_or_was_refused_changes_no_file() {
    let mut agent = started();
    let input = json!({"file_path": "/work/project/a.txt"});

    read(&mut agent, tool_use("t1", "Write", &input));
    let events = read(&mut agent, tool_result("t1", json!("refused"), true));

    let expected = Event::ToolFinished {
        id: "t1".to_owned(),
        output: "refused".to_owned(),
        failed: true,
    };
    assert_eq!(events, [expected]);
}

#[test]
fn a_second_result_of_a_tool_call_changes_no_file_again() {
    let mut agent = started();
    let input = json!({"file_path": "/work/project/a.txt"});
    let finished = || tool_result("t1", json!("done"), false);

    read(&mut agent, tool_use("t1", "Write", &input));
    read(&mut agent, finished());
    let events = read(&mut agent, finished());

    assert!(
        matches!(events[..], [Event::ToolFinished { .. }]),
        "{events:?}"
    );
}

#[test]
fn a_tool_that_reads_a_file_does_not_change_it() {
    let mut agent = started();
    let input = json!({"file_path": "/work/project/a.txt"});

    read(&mut agent, tool_use("t1", "Read", &input));
    let events = read(&mut agent, tool_result("t1", json!("x"), false));

    assert!(
        matches!(events[..], [Event::ToolFinished { .. }]),
        "{events:?}"
    );
}

#[test]
fn output_in_pieces_is_put_together() {
    let content = json!([{"type": "text", "text": "one"}, {"type": "image", "source": {}},
        {"type": "text", "text": "two"}]);

    let events = read(&mut started(), tool_result("t1", content, false));

    let expected = Event::ToolFinished {
        id: "t1".to_owned(),
        output: "one\n[image]\ntwo".to_owned(),
        failed: false,
    };
    assert_eq!(events, [expected]);
}

#[test]
fn the_end_of_a_turn_reports_what_every_model_used_and_waits() {
    let mut agent = started();
    read(&mut agent, init(SESSION, "default"));

    let events = read(
        &mut agent,
        result("success", false, json!({"result": "done"})),
    );

    assert_eq!(events, [USED, Event::Waiting]);
}

#[test]
fn a_turn_without_tokens_has_no_usage() {
    let mut agent = started();
    read(&mut agent, init(SESSION, "default"));
    let line = json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "", "model_usage_since_last_result": {}});

    assert_eq!(read(&mut agent, line), [Event::Waiting]);
}

#[test]
fn what_it_cannot_use_is_left_out() {
    let mut agent = started();

    for line in [
        json!({"type": "system", "subtype": "status", "status": "requesting"}),
        json!({"type": "system", "subtype": "informational", "level": "notice",
            "content": "PreToolUse:Bash says: careful"}),
        json!({"type": "conversation_reset"}),
        json!({"type": "rate_limit_event"}),
        json!({"type": "user", "message": {"role": "user", "content": "a note"}}),
    ] {
        assert_eq!(agent.receive(&line.to_string()).events, [], "{line}");
    }
}
