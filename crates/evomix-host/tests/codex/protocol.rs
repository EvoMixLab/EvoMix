//! Cases that the recorded sessions do not contain, written after the protocol of Codex 0.179.0.

use evomix_host::{Agent, ApprovalMode, Codex, CodexSettings, Event, Setup};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;

fn chosen(approval: Option<ApprovalMode>) -> CodexSettings {
    CodexSettings {
        model: Some("example-model".to_owned()),
        effort: Some("high".to_owned()),
        approval,
    }
}

/// Answers the handshake, and returns what was written for it.
fn open(talk: &mut Talk) -> TestResult<Vec<Value>> {
    talk.receive(r#"{"id":1,"result":{}}"#);
    talk.receive(r#"{"id":2,"result":{"thread":{"id":"mine"}}}"#);
    talk.take_lines()
}

/// A session that is ready, with nothing left to read.
fn ready() -> TestResult<Talk> {
    let mut talk = Talk::start(Codex::new(CodexSettings::default()), None);
    open(&mut talk)?;
    talk.take_events();
    Ok(talk)
}

fn notify(talk: &mut Talk, method: &str, params: Value) {
    talk.receive(&json!({ "method": method, "params": params }).to_string());
}

fn start_turn(talk: &mut Talk) {
    let params = json!({"threadId": "mine", "turn": {"id": "turn-1"}});
    notify(talk, "turn/started", params);
}

fn item(talk: &mut Talk, method: &str, item: Value) {
    let params = json!({"threadId": "mine", "turnId": "turn-1", "item": item});
    notify(talk, method, params);
}

fn delta(talk: &mut Talk, thread: &str, piece: &str) {
    let params = json!({"threadId": thread, "itemId": "message-1", "delta": piece});
    notify(talk, "item/agentMessage/delta", params);
}

fn text(piece: &str) -> Event {
    Event::Text(piece.to_owned())
}

fn failed(message: &str) -> Event {
    Event::Failed(message.to_owned())
}

#[test]
fn codex_runs_as_an_app_server() {
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
    };
    let codex = Codex::new(CodexSettings::default());
    assert_eq!(codex.arguments(&setup), ["app-server"]);
}

#[test]
fn codex_passes_the_marks_of_a_session_on_to_what_it_runs() {
    let variables = [
        ("EVOMIX_SESSION", "1-0-2"),
        ("EVOMIX_SESSION_CHECK", "1-0-2"),
    ];
    let codex = Codex::new(CodexSettings::default());

    let expected = [
        "-c",
        "shell_environment_policy.set.EVOMIX_SESSION=\"1-0-2\"",
        "-c",
        "shell_environment_policy.set.EVOMIX_SESSION_CHECK=\"1-0-2\"",
    ];
    assert_eq!(codex.arguments_to_pass_on(&variables), expected);
}

#[test]
fn each_approval_mode_sets_the_sandbox_and_when_codex_asks() -> TestResult {
    for (mode, sandbox, approval) in [
        (ApprovalMode::ReadOnly, "read-only", "on-request"),
        (ApprovalMode::Auto, "workspace-write", "on-request"),
        (ApprovalMode::FullAccess, "danger-full-access", "never"),
    ] {
        let mut talk = Talk::start(Codex::new(chosen(Some(mode))), None);

        let written = open(&mut talk)?;

        let expected = json!({"cwd": "/work", "model": "example-model",
            "approvalPolicy": approval, "sandbox": sandbox});
        assert_eq!(written[2]["params"], expected);
    }
    Ok(())
}

#[test]
fn without_settings_codex_uses_its_own_configuration() -> TestResult {
    let mut talk = Talk::start(Codex::new(CodexSettings::default()), None);
    let written = open(&mut talk)?;
    assert_eq!(written[2]["params"], json!({"cwd": "/work"}));

    talk.send("hello");

    let expected = json!({"threadId": "mine", "input": [{"type": "text", "text": "hello"}]});
    assert_eq!(talk.take_lines()?[0]["params"], expected);
    Ok(())
}

#[test]
fn settings_also_apply_to_a_resumed_session() -> TestResult {
    let settings = chosen(Some(ApprovalMode::FullAccess));
    let mut talk = Talk::start(Codex::new(settings), Some("earlier"));

    let written = open(&mut talk)?;
    talk.send("hello");

    assert_eq!(written[2]["method"], "thread/resume");
    let expected = json!({"threadId": "earlier", "cwd": "/work", "excludeTurns": true,
        "model": "example-model", "approvalPolicy": "never", "sandbox": "danger-full-access"});
    assert_eq!(written[2]["params"], expected);
    assert_eq!(talk.take_lines()?[0]["params"]["effort"], "high");
    Ok(())
}

#[test]
fn a_session_that_cannot_start_says_why() -> TestResult {
    let mut talk = Talk::start(Codex::new(CodexSettings::default()), None);
    talk.send("too early");

    talk.receive(r#"{"id":1,"result":{}}"#);
    talk.receive(r#"{"id":2,"error":{"code":-32600,"message":"the disk is full"}}"#);

    let message = "Codex cannot start a session: the disk is full";
    assert_eq!(talk.take_events(), [failed(message), failed(message)]);
    assert_eq!(talk.take_lines()?.len(), 3, "only the handshake");
    Ok(())
}

#[test]
fn a_refused_message_is_reported_and_codex_waits() -> TestResult {
    let mut talk = ready()?;

    talk.send("hello");
    talk.receive(r#"{"id":3,"error":{"code":-32600,"message":"too long"}}"#);

    let expected = [
        failed("Codex refused the message: too long"),
        Event::Waiting,
    ];
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

#[test]
fn a_message_refused_while_codex_works_does_not_end_the_turn() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    start_turn(&mut talk);

    talk.send("two");
    talk.receive(r#"{"id":4,"error":{"code":-32600,"message":"it is compacting"}}"#);

    let expected = [failed("Codex refused the message: it is compacting")];
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

#[test]
fn a_request_that_evomix_does_not_know_is_refused() -> TestResult {
    let mut talk = ready()?;

    talk.receive(r#"{"id":7,"method":"item/tool/requestUserInput","params":{}}"#);

    let answer = json!({"id": 7, "error":
        {"code": -32601, "message": "EvoMix cannot answer this yet"}});
    assert_eq!(talk.take_lines()?, [answer]);
    let message = "Codex asked for item/tool/requestUserInput, which EvoMix cannot answer yet.";
    assert_eq!(talk.take_events(), [failed(message)]);
    Ok(())
}

#[test]
fn a_request_for_more_permissions_grants_none() -> TestResult {
    let mut talk = ready()?;

    talk.receive(r#"{"id":8,"method":"item/permissions/requestApproval","params":{}}"#);

    let answer = json!({"id": 8, "result": {"permissions": {}, "scope": "turn"}});
    assert_eq!(talk.take_lines()?, [answer]);
    let message = "Codex asked for more permissions, which needs your approval. \
        EvoMix cannot ask you yet, so it granted none.";
    assert_eq!(talk.take_events(), [failed(message)]);
    Ok(())
}

#[test]
fn the_work_of_sub_agents_is_left_out_but_their_requests_are_answered() -> TestResult {
    let mut talk = ready()?;

    delta(&mut talk, "other", "from a sub-agent");
    delta(&mut talk, "mine", "from the agent");
    talk.receive(
        r#"{"id":9,"method":"item/fileChange/requestApproval","params":{"threadId":"other"}}"#,
    );

    assert_eq!(talk.take_events()[0], text("from the agent"));
    let answer = json!({"id": 9, "result": {"decision": "decline"}});
    assert_eq!(talk.take_lines()?, [answer]);
    Ok(())
}

#[test]
fn a_whole_message_without_pieces_is_text() -> TestResult {
    let mut talk = ready()?;
    let message = json!({"type": "agentMessage", "id": "message-1", "text": "All at once."});

    item(&mut talk, "item/completed", message);

    assert_eq!(talk.take_events(), [text("All at once.")]);
    Ok(())
}

#[test]
fn a_renamed_file_changes_under_both_names() -> TestResult {
    let mut talk = ready()?;
    let change = json!({"path": "/work/old", "diff": "",
        "kind": {"type": "update", "move_path": "/work/new"}});

    let done = json!({"type": "fileChange", "id": "call-1", "status": "completed",
        "changes": [change]});
    item(&mut talk, "item/completed", done);

    let events = talk.take_events();
    let changed = |path: &str| Event::FileChanged { path: path.into() };
    assert_eq!(events[1..], [changed("/work/old"), changed("/work/new")]);
    Ok(())
}

#[test]
fn usage_that_is_repeated_is_not_counted_twice() -> TestResult {
    let mut talk = ready()?;
    start_turn(&mut talk);
    for (input, last) in [(100, 100), (100, 100), (150, 50)] {
        let usage = json!({"total": {"inputTokens": input, "outputTokens": input / 10},
            "last": {"inputTokens": last, "outputTokens": last / 10}});
        let params = json!({"threadId": "mine", "turnId": "turn-1", "tokenUsage": usage});
        notify(&mut talk, "thread/tokenUsage/updated", params);
    }

    let usage = |input_tokens, output_tokens| Event::Usage {
        input_tokens,
        output_tokens,
    };
    assert_eq!(talk.take_events(), [usage(100, 10), usage(50, 5)]);
    Ok(())
}

#[test]
fn a_turn_that_ends_badly_still_waits_for_the_next_message() -> TestResult {
    let mut talk = ready()?;
    let error = json!({"message": "the model is gone", "additionalDetails": "try another"});

    for (status, error) in [("failed", error), ("interrupted", Value::Null)] {
        let turn = json!({"id": "turn-1", "status": status, "error": error});
        notify(
            &mut talk,
            "turn/completed",
            json!({"threadId": "mine", "turn": turn}),
        );
    }

    let message = "the model is gone\ntry another";
    let expected = [failed(message), Event::Waiting, Event::Waiting];
    assert_eq!(talk.take_events(), expected);
    Ok(())
}

#[test]
fn what_cannot_be_read_is_reported() -> TestResult {
    let mut talk = ready()?;

    talk.receive("Segmentation fault");
    item(
        &mut talk,
        "item/started",
        json!({"type": "commandExecution"}),
    );

    let events = talk.take_events();
    let line = "Codex wrote a line that is not a message: Segmentation fault";
    assert_eq!(events[0], failed(line));
    let item = "EvoMix cannot read item/started of Codex: missing field `id`";
    assert_eq!(events[1], failed(item));
    Ok(())
}
