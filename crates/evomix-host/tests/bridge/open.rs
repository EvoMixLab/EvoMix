//! Opening a session: what Claude Code is asked, and what EvoMix learns from its answers.

use evomix_host::{ClaudeCode, Event};
use serde_json::json;

use crate::TestResult;
use crate::talk::{FOLDER, Talk, failed, ready};

const MODEL: &str = "example-model";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const WITHOUT_VERSION: &str = "Claude Code cannot start a session.\n\
    Fix the cause, and then send the message again.\n\
    EvoMix cannot read the answer of Claude Code: ";

/// Claude Code has answered `initialize` with version 1. The lines after it stay unread.
fn answered(resume: Option<&str>, model: Option<&str>) -> TestResult<Talk> {
    let mut talk = Talk::start(resume, model);
    talk.take_lines()?;
    talk.answer(1, json!({"protocolVersion": 1}));
    Ok(talk)
}

fn opened(session: &str) -> Event {
    Event::Ready {
        session: session.to_owned(),
    }
}

#[test]
fn start_asks_for_version_one_and_names_evomix_with_its_three_extensions() -> TestResult {
    let lines = Talk::start(None, None).take_lines()?;
    let [line] = lines.as_slice() else {
        panic!("only the handshake, not {lines:?}");
    };
    assert_eq!(line["jsonrpc"], "2.0");
    assert_eq!(line["id"], 1);
    assert_eq!(line["method"], "initialize");
    assert_eq!(line["params"]["protocolVersion"], 1);
    let extensions =
        json!({"evomix/problem": true, "evomix/messageTaken": true, "evomix/ownWork": true});
    assert_eq!(line["params"]["clientCapabilities"]["_meta"], extensions);
    assert_eq!(line["params"]["clientInfo"]["name"], "evomix");
    assert_eq!(line["params"]["clientInfo"]["version"], VERSION);
    Ok(())
}

#[test]
fn a_new_session_gets_the_folder_no_servers_and_the_model_when_there_is_one() -> TestResult {
    let with_model = json!({"cwd": FOLDER, "mcpServers": [], "_meta": {"evomix/model": MODEL}});
    for (model, params) in [
        (None, json!({"cwd": FOLDER, "mcpServers": []})),
        (Some(MODEL), with_model),
    ] {
        let lines = answered(None, model)?.take_lines()?;
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["id"], 2);
        assert_eq!(lines[0]["method"], "session/new");
        assert_eq!(lines[0]["params"], params);
    }
    Ok(())
}

#[test]
fn a_new_session_is_ready_with_the_identifier_that_claude_code_gave() -> TestResult {
    let mut talk = answered(None, None)?;
    talk.take_lines()?;
    talk.answer(2, json!({"sessionId": "abc"}));
    assert_eq!(talk.take_events(), [opened("abc")]);
    Ok(())
}

#[test]
fn a_session_that_resumes_goes_on_with_its_identifier_and_the_model() -> TestResult {
    let mut talk = answered(Some("earlier"), Some(MODEL))?;
    let lines = talk.take_lines()?;
    assert_eq!(lines[0]["method"], "session/resume");
    let params = json!({"sessionId": "earlier", "cwd": FOLDER, "_meta": {"evomix/model": MODEL}});
    assert_eq!(lines[0]["params"], params);
    talk.answer(2, json!({}));
    assert_eq!(talk.take_events(), [opened("earlier")]);
    Ok(())
}

/// Claude Code would go on in the mode in which it has ended. A new session has none to go on in.
#[test]
fn a_session_goes_on_in_the_manual_mode_if_it_has_to() -> TestResult {
    let manual = json!({"evomix/model": MODEL, "evomix/permissionMode": "manual"});
    for (resume, meta) in [
        (Some("earlier"), manual),
        (None, json!({"evomix/model": MODEL})),
    ] {
        let mut talk = Talk::start_with(ClaudeCode::new().in_manual_mode(), resume, Some(MODEL));
        talk.take_lines()?;
        talk.answer(1, json!({"protocolVersion": 1}));
        assert_eq!(talk.take_lines()?[0]["params"]["_meta"], meta);
    }
    Ok(())
}

#[test]
fn a_session_that_cannot_start_says_so_and_starts_again() -> TestResult {
    let mut talk = Talk::start(None, None);
    talk.take_lines()?;
    talk.fail(1, json!({"code": -32603, "message": "Missing"}));
    let reason = "Claude Code cannot start a session.\n\
        Fix the cause, and then send the message again.\nMissing";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    assert!(talk.take_lines()?.is_empty());
    Ok(())
}

#[test]
fn a_sign_in_failure_at_the_start_says_how_to_sign_in() -> TestResult {
    let mut talk = answered(None, None)?;
    talk.take_lines()?;
    let error = json!({"code": -32000, "message": "Authentication failed.",
        "data": {"kind": "authentication_failed", "detail": ""}});
    talk.fail(2, error);
    let reason = "Claude Code could not sign in.\n\
        Run \"claude\" in a terminal and sign in. Then send the message again.";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn a_resumed_session_that_cannot_be_found_says_that_claude_code_cannot_go_on() -> TestResult {
    let mut talk = answered(Some("earlier"), None)?;
    talk.take_lines()?;
    talk.fail(2, json!({"code": -32002, "message": "Session not found"}));
    let reason = "Claude Code cannot go on with this session.\n\
        Send the message again, or start a new session.\nSession not found";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn settings_that_keep_the_events_from_evomix_are_named_before_the_next_message() -> TestResult {
    for (resume, headline) in [
        (None, "Claude Code cannot start a session."),
        (
            Some("earlier"),
            "Claude Code cannot go on with this session.",
        ),
    ] {
        let mut talk = answered(resume, None)?;
        talk.take_lines()?;
        let data =
            json!({"kind": "hooks_unreachable", "detail": "The setting disableAllHooks is on"});
        talk.fail(
            2,
            json!({"code": -31000, "message": "the words of the server", "data": data}),
        );
        let reason = format!(
            "{headline}\nChange its settings, and then send the message again.\n\
             The setting disableAllHooks is on"
        );
        assert_eq!(talk.take_events(), [failed(&reason), Event::Waiting]);
        assert!(talk.start_again);
    }
    Ok(())
}

/// The message of the server can say what to do, and the detail only what has happened.
#[test]
fn a_start_failure_that_the_app_does_not_know_shows_all_that_was_said_once() -> TestResult {
    let happened = "Claude Code did not get ready within 30 seconds.";
    let with_advice = format!("{happened} Open its terminal to see what it asks.");
    for (message, detail, shown) in [
        (with_advice.as_str(), happened, with_advice.clone()),
        (
            "Open its terminal.",
            happened,
            format!("Open its terminal.\n{happened}"),
        ),
        ("Open its terminal.", "", "Open its terminal.".to_owned()),
        ("", happened, happened.to_owned()),
        ("", "", "Claude Code gave no reason.".to_owned()),
    ] {
        let mut talk = answered(None, None)?;
        talk.take_lines()?;
        let data = json!({"kind": "startup_not_ready", "detail": detail});
        talk.fail(2, json!({"code": -31000, "message": message, "data": data}));
        let reason = format!(
            "Claude Code cannot start a session.\nFix the cause, and then send the message again.\n{shown}"
        );
        assert_eq!(talk.take_events(), [failed(&reason), Event::Waiting]);
    }
    Ok(())
}

#[test]
fn a_protocol_version_other_than_one_is_refused_before_the_session_is_asked_for() -> TestResult {
    let mut talk = Talk::start(None, None);
    talk.take_lines()?;
    talk.answer(1, json!({"protocolVersion": 2}));
    let reason = "Claude Code cannot start a session.\n\
        Update EvoMix or Claude Code, and then send the message again.\n\
        Claude Code answered with protocol version 2, and EvoMix needs version 1.";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    assert!(talk.take_lines()?.is_empty(), "no session is asked for");
    Ok(())
}

#[test]
fn a_new_session_without_an_identifier_is_refused() -> TestResult {
    let mut talk = answered(None, None)?;
    talk.take_lines()?;
    talk.answer(2, json!({}));
    let reason = "Claude Code cannot start a session.\n\
        Fix the cause, and then send the message again.\n\
        Claude Code did not say which session it has opened.";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn a_message_before_the_session_is_open_is_refused_and_starts_again() -> TestResult {
    let mut talk = Talk::start(None, None);
    talk.send("too early");
    let reason = "Claude Code has not opened a session yet.\nSend the message again.";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    assert_eq!(talk.take_lines()?.len(), 1, "only the handshake");
    Ok(())
}

#[test]
fn a_start_answer_without_a_protocol_version_is_refused_and_starts_again() -> TestResult {
    let mut talk = Talk::start(None, None);
    talk.take_lines()?;
    talk.answer(1, json!({}));
    let events = talk.take_events();
    let [Event::Failed(reason), Event::Waiting] = events.as_slice() else {
        panic!("a failure and then waiting, not {events:?}");
    };
    assert!(reason.starts_with(WITHOUT_VERSION), "{reason}");
    assert!(talk.start_again);
    assert!(talk.take_lines()?.is_empty(), "no session is asked for");
    Ok(())
}

#[test]
fn a_line_that_is_no_message_is_reported_with_its_start() -> TestResult {
    let mut talk = Talk::start(None, None);
    talk.take_lines()?;
    talk.receive("not a message");
    let reason = "Claude Code sent a line that EvoMix cannot read.\n\
        If it happens again, update EvoMix.\nnot a message";
    assert_eq!(talk.take_events(), [failed(reason)]);
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn an_answer_that_comes_twice_is_reported_and_asks_for_nothing_new() -> TestResult {
    let mut talk = ready()?;
    talk.answer(1, json!({"protocolVersion": 1}));
    talk.answer(2, json!({"sessionId": "other"}));
    let reason = "Claude Code answered a request that EvoMix does not wait for.\n\
        If it happens again, update EvoMix.";
    assert_eq!(talk.take_events(), [failed(reason), failed(reason)]);
    assert!(talk.take_lines()?.is_empty(), "nothing is asked again");
    Ok(())
}
