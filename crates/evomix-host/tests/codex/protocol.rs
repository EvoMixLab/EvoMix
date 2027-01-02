//! Cases that the recorded sessions do not contain, written after the protocol of Codex 0.179.0.

use evomix_host::{Agent, ApprovalMode, Codex, CodexSettings, Event, Setup, Version};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{delta, failed, item, notify, open, ready, refuse, start_turn, text};

fn chosen(approval: Option<ApprovalMode>) -> CodexSettings {
    CodexSettings {
        effort: Some("high".to_owned()),
        approval,
    }
}

#[test]
fn codex_runs_as_an_app_server() {
    let setup = Setup {
        folder: "/work".into(),
        resume: None,
        model: None,
    };
    let codex = Codex::new(CodexSettings::default());
    assert_eq!(codex.arguments(&setup), ["app-server"]);
    // Release 0.150.0 cannot resume a session without its whole history.
    assert_eq!(Codex::LOWEST_VERSION, Version::new(0, 160, 0));
    let messages = (Codex::TAKES_MESSAGES_WHILE_WORKING, Codex::LONGEST_TEXT);
    assert_eq!(messages, (true, 1_048_576));
}

#[test]
fn each_approval_mode_sets_the_sandbox_and_when_codex_asks() -> TestResult {
    for (mode, sandbox, approval) in [
        (ApprovalMode::ReadOnly, "read-only", "on-request"),
        (ApprovalMode::Auto, "workspace-write", "on-request"),
        (ApprovalMode::FullAccess, "danger-full-access", "never"),
    ] {
        let mut talk = Talk::start(Codex::new(chosen(Some(mode))), None, None);

        let written = open(&mut talk)?;

        let expected = json!({"cwd": "/work", "approvalPolicy": approval, "sandbox": sandbox});
        assert_eq!(written[2]["params"], expected);
    }
    Ok(())
}

#[test]
fn the_model_is_passed_when_a_session_starts_and_when_it_goes_on() -> TestResult {
    for (earlier, method) in [(None, "thread/start"), (Some("earlier"), "thread/resume")] {
        let codex = Codex::new(CodexSettings::default());
        let mut talk = Talk::start(codex, earlier, Some("example-model"));

        let written = open(&mut talk)?;

        assert_eq!(written[2]["method"], method);
        assert_eq!(written[2]["params"]["model"], "example-model");
    }
    Ok(())
}

#[test]
fn without_settings_codex_uses_its_own_configuration() -> TestResult {
    let mut talk = Talk::start(Codex::new(CodexSettings::default()), None, None);
    let written = open(&mut talk)?;
    assert_eq!(written[2]["params"], json!({"cwd": "/work"}));

    talk.send("hello");

    let expected = json!({"threadId": "mine", "clientUserMessageId": "1",
        "input": [{"type": "text", "text": "hello"}]});
    assert_eq!(talk.take_lines()?[0]["params"], expected);
    Ok(())
}

#[test]
fn settings_also_apply_to_a_resumed_session() -> TestResult {
    let settings = chosen(Some(ApprovalMode::FullAccess));
    let mut talk = Talk::start(Codex::new(settings), Some("earlier"), None);

    let written = open(&mut talk)?;
    talk.send("hello");

    assert_eq!(written[2]["method"], "thread/resume");
    let expected = json!({"threadId": "earlier", "cwd": "/work", "excludeTurns": true,
        "approvalPolicy": "never", "sandbox": "danger-full-access"});
    assert_eq!(written[2]["params"], expected);
    assert_eq!(talk.take_lines()?[0]["params"]["effort"], "high");
    Ok(())
}

/// The host waits until Codex is ready, so this message would be a mistake of EvoMix.
#[test]
fn a_message_without_a_session_is_reported() -> TestResult {
    let mut talk = Talk::start(Codex::new(CodexSettings::default()), None, None);

    talk.send("too early");

    let message = "Codex has not opened a session yet.\nSend the message again.";
    assert_eq!(talk.take_events(), [failed(message), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (0, true));
    assert_eq!(talk.take_lines()?.len(), 1, "only the handshake");
    Ok(())
}

#[test]
fn a_refused_message_is_reported_and_codex_waits() -> TestResult {
    let mut talk = ready()?;

    talk.send("hello");
    refuse(&mut talk, 3, "too long");

    let message = "Codex refused the message.\nSend the message again.\ntoo long";
    assert_eq!(talk.take_events(), [failed(message), Event::Waiting]);
    Ok(())
}

#[test]
fn a_message_refused_while_codex_works_does_not_end_the_turn() -> TestResult {
    let mut talk = ready()?;
    // Codex also begins turns by itself, for example when a sub-agent has finished.
    start_turn(&mut talk, "turn-1");

    talk.send("hello");
    refuse(&mut talk, 3, "it is compacting");

    let message = "Codex refused the message.\nSend the message again.\nit is compacting";
    assert_eq!(talk.take_events(), [failed(message)]);
    assert!(talk.start_again);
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
fn the_work_of_sub_agents_is_left_out() -> TestResult {
    let mut talk = ready()?;
    delta(&mut talk, "other", "from a sub-agent");
    delta(&mut talk, "mine", "from the agent");
    assert_eq!(talk.take_events(), [text("from the agent")]);
    Ok(())
}

/// Nobody can be asked about these yet.
#[test]
fn an_input_and_a_connection_are_declined() -> TestResult {
    let connection = json!({"kind": "command", "command": "curl", "networkApprovalContext":
        {"host": "example.com", "protocol": "https"}});
    for (params, what) in [
        (json!({"kind": "writeStdin"}), "type into a running program"),
        (connection, "connect to example.com"),
    ] {
        let mut talk = ready()?;
        let request = json!({"id": 9, "method": "item/commandExecution/requestApproval",
            "params": params});
        talk.receive(&request.to_string());
        let answer = json!({"id": 9, "result": {"decision": "decline"}});
        assert_eq!(talk.take_lines()?, [answer]);
        let message = format!(
            "Codex asked to {what}, which needs your approval. \
             EvoMix cannot ask you yet, so it declined."
        );
        assert_eq!(talk.take_events(), [failed(&message)]);
    }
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
fn what_an_mcp_tool_returns_besides_text_is_named() -> TestResult {
    let mut talk = ready()?;
    let image = json!({"content": [{"type": "text", "text": "a chart"}, {"type": "image"}]});
    let structured = json!({"content": [], "structuredContent": {"temperature": 21}});

    for result in [image, structured] {
        let call = json!({"type": "mcpToolCall", "id": "call-1", "server": "echo",
            "tool": "say", "status": "completed", "arguments": {}, "result": result});
        item(&mut talk, "item/completed", call);
    }

    let done = |output: &str| Event::ToolFinished {
        id: "call-1".to_owned(),
        output: output.to_owned(),
        failed: false,
    };
    let expected = [done("a chart\n[image]"), done(r#"{"temperature":21}"#)];
    assert_eq!(talk.take_events(), expected);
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
    start_turn(&mut talk, "turn-1");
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
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn what_cannot_be_read_is_reported() -> TestResult {
    let mut talk = ready()?;

    talk.receive("Segmentation fault");
    talk.receive(r#"{"id":"3","result":{}}"#);
    item(
        &mut talk,
        "item/started",
        json!({"type": "commandExecution"}),
    );

    let events = talk.take_events();
    let line = "Codex wrote a line that is not a message: Segmentation fault";
    assert_eq!(events[0], failed(line));
    let line = r#"Codex wrote a line that is not a message: {"id":"3","result":{}}"#;
    assert_eq!(events[1], failed(line));
    let item = "EvoMix cannot read item/started of Codex: missing field `id`";
    assert_eq!(events[2], failed(item));
    Ok(())
}
