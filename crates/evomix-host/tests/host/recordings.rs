//! Real sessions of Claude Code, recorded in an empty folder and replayed line by line.

use std::path::PathBuf;

use evomix_host::{Agent, ClaudeCode, Event, PermissionMode};
use serde_json::json;

use crate::claude::{SESSION, setup};

const CALC: &str = "/work/project/calc.py";
const CREATED: &str = "File created successfully at: /work/project/calc.py \
    (file state is current in your context — no need to Read it back)";
const UPDATED: &str = "The file /work/project/calc.py has been updated successfully. \
    (file state is current in your context — no need to Read it back)";
const REFUSED: &str = "Permission for this tool use was denied. It requires approval, and this \
    session has no approval surface — nobody can answer a permission prompt here — so it was \
    denied automatically. The action was NOT performed; do not claim it succeeded, and do not \
    retry it: this action, and anything else that requires approval, will be denied the same \
    way for the rest of this session. Tell the user what was blocked and why you needed it, \
    then continue with the parts of the task that do not require approval. What required \
    approval: This command requires approval";

/// What a session with this recording tells, and the identifier that the session has.
///
/// The recordings name `SESSION` where Claude Code repeats the identifier that it was given.
fn replay(mode: Option<PermissionMode>, resume: bool, recording: &str) -> (String, Vec<Event>) {
    let mut agent = ClaudeCode::new(None, mode);
    let setup = setup(resume.then_some(SESSION));
    let session = agent.arguments(&setup).pop().unwrap_or_default();
    agent.start(&setup);
    let recording = recording.replace(SESSION, &session);
    let events = recording
        .lines()
        .flat_map(|line| agent.receive(line).events);
    (session, events.collect())
}

fn ready(session: &str) -> Event {
    let session = session.to_owned();
    Event::Ready { session }
}

fn tool(id: &str, tool: &str, input: serde_json::Value) -> Event {
    Event::ToolStarted {
        id: id.to_owned(),
        tool: tool.to_owned(),
        input: input.to_string(),
    }
}

fn finished(id: &str, output: &str, failed: bool) -> Event {
    Event::ToolFinished {
        id: id.to_owned(),
        output: output.to_owned(),
        failed,
    }
}

fn changed(path: &str) -> Event {
    Event::FileChanged {
        path: PathBuf::from(path),
    }
}

fn usage(input_tokens: u64, output_tokens: u64) -> Event {
    Event::Usage {
        input_tokens,
        output_tokens,
    }
}

fn texts<const COUNT: usize>(pieces: [&str; COUNT]) -> impl Iterator<Item = Event> {
    pieces
        .into_iter()
        .map(|piece| Event::Text(piece.to_owned()))
}

#[test]
fn a_coding_task_with_a_command_that_is_refused() {
    let recording = include_str!("recordings/coding.jsonl");

    let (session, events) = replay(Some(PermissionMode::AcceptEdits), false, recording);

    let write = json!({"file_path": CALC, "content": "def add(a, b):\n    return a + b\n"});
    let edit = json!({"replace_all": false, "file_path": CALC,
        "old_string": "def add(a, b):\n    return a + b\n",
        "new_string": "def add(a, b):\n    return a + b\n\n\n\
            def subtract(a, b):\n    return a - b\n"});
    let run = json!({"command": "python3 -c 'import calc; print(calc.add(2, 3))'",
        "description": "Run calc.add(2, 3) to verify the module works"});
    let mut expected = vec![
        ready(&session),
        tool("toolu_0001", "Write", write),
        finished("toolu_0001", CREATED, false),
        changed(CALC),
        tool("toolu_0002", "Edit", edit),
        finished("toolu_0002", UPDATED, false),
        changed(CALC),
        tool("toolu_0003", "Bash", run),
        finished("toolu_0003", REFUSED, true),
    ];
    expected.extend(texts([
        "I created `calc.",
        "py` with `add(a,",
        " b)` and used",
        " Edit to add `subtract",
        "(a, b)` below it",
        ". I could not run `python3",
        " -c 'import calc",
        "; print(calc.add(",
        "2, 3))'`",
        " because Bash was denied:",
        " this",
        " session has no approval surface,",
        " so I did not retry.",
    ]));
    expected.extend([usage(56_418, 725), Event::Waiting]);
    assert_eq!(events, expected);
}

#[test]
fn a_resumed_session_that_is_then_cleared() {
    let recording = include_str!("recordings/resume.jsonl");

    let (session, events) = replay(None, true, recording);

    let cleared = "00000000-0000-4000-8000-000000000002";
    let expected = [
        ready(&session),
        Event::Text("calc.py".to_owned()),
        usage(19_536, 6),
        Event::Waiting,
        ready(cleared),
        Event::Waiting,
        Event::Text("fresh".to_owned()),
        usage(18_406, 5),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
}

#[test]
fn a_subagent_changes_a_file() {
    let recording = include_str!("recordings/subagent.jsonl");

    let (session, events) = replay(Some(PermissionMode::AcceptEdits), false, recording);

    let file = "/work/project/sub.txt";
    let agent = json!({"description": "Create sub.txt with y", "subagent_type": "general-purpose",
        "run_in_background": false,
        "prompt": "Use the Write tool to create the file sub.txt in the working directory \
            /work/project, with the content `y`. Then answer with the word subdone and nothing \
            else."});
    let created = "File created successfully at: /work/project/sub.txt \
        (file state is current in your context — no need to Read it back)";
    let report = "  <tools-used-before-summary>Write</tools-used-before-summary>\n  \n\
        [Subagent hand-back] The report follows:\n  subdone\nagentId: agent1 (use SendMessage \
        with to: 'agent1', summary: '<5-10 word recap>' to continue this agent)\n<usage>\
        subagent_tokens: 12677\ntool_uses: 1\nduration_ms: 3003</usage>";
    let expected = [
        ready(&session),
        tool("toolu_0001", "Agent", agent),
        tool(
            "toolu_0002",
            "Write",
            json!({"file_path": file, "content": "y"}),
        ),
        finished("toolu_0002", created, false),
        changed(file),
        finished("toolu_0001", report, false),
        Event::Text("done".to_owned()),
        usage(61_761, 354),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
}

#[test]
fn a_server_that_cannot_be_reached() {
    let recording = include_str!("recordings/api-error.jsonl");

    let (session, events) = replay(None, false, recording);

    let error = "API Error: Connection refused — a firewall or proxy may be blocking it \
        (ECONNREFUSED)";
    let expected = [
        ready(&session),
        Event::Failed(error.to_owned()),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
}

#[test]
fn a_session_that_cannot_be_resumed() {
    let recording = include_str!("recordings/unknown-session.jsonl");

    let (session, events) = replay(None, true, recording);

    let error = format!("No conversation found with session ID: {session}");
    assert_eq!(events, [Event::Failed(error)]);
}
