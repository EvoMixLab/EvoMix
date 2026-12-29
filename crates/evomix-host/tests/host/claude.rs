mod failures;
mod turns;
mod unreadable;

use evomix_host::{Agent, ClaudeCode, Event, PermissionMode, Setup, Step};
use serde_json::{Value, json};

use crate::TestResult;

/// The session that the tests resume.
pub const SESSION: &str = "00000000-0000-4000-8000-000000000001";

pub fn setup(resume: Option<&str>) -> Setup {
    Setup {
        folder: "/work/project".into(),
        resume: resume.map(ToOwned::to_owned),
    }
}

/// An agent that has resumed `SESSION` and waits for Claude Code to answer.
pub fn started() -> ClaudeCode {
    let mut agent = ClaudeCode::new(None, None);
    agent.start(&setup(Some(SESSION)));
    agent
}

pub fn read(agent: &mut ClaudeCode, line: Value) -> Vec<Event> {
    agent.receive(&line.to_string()).events
}

/// The line that starts a turn.
pub fn init(session: &str, mode: &str) -> Value {
    json!({"type": "system", "subtype": "init", "session_id": session, "permissionMode": mode,
        "model": "claude-opus-5-6"})
}

fn only_line(step: Step) -> TestResult<Value> {
    assert_eq!(step.events, []);
    let [line] = step.lines.as_slice() else {
        return Err(format!("not one line: {:?}", step.lines).into());
    };
    assert!(!line.contains('\n'), "{line}");
    Ok(serde_json::from_str(line)?)
}

/// The answer to the request that `start` sends.
fn answer(request: &Value, response: Value) -> Value {
    let mut answer = json!({"type": "control_response", "response": response});
    answer["response"]["request_id"] = request["request_id"].clone();
    answer
}

fn after<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    let position = arguments.iter().position(|argument| argument == flag)?;
    arguments.get(position + 1).map(String::as_str)
}

#[test]
fn claude_code_talks_json_and_asks_nobody_for_permission() {
    let arguments = ClaudeCode::new(None, None).arguments(&setup(None));

    for flag in ["--print", "--verbose", "--include-partial-messages"] {
        assert!(arguments.contains(&flag.to_owned()), "{flag}");
    }
    assert_eq!(after(&arguments, "--input-format"), Some("stream-json"));
    assert_eq!(after(&arguments, "--output-format"), Some("stream-json"));
    assert_eq!(after(&arguments, "--permission-prompts"), Some("none"));
    for flag in ["--model", "--permission-mode", "--resume"] {
        assert!(!arguments.contains(&flag.to_owned()), "{flag}");
    }
}

#[test]
fn a_new_session_gets_an_identifier_of_its_own() -> TestResult {
    let new = |agent: ClaudeCode| {
        let arguments = agent.arguments(&setup(None));
        after(&arguments, "--session-id").map(ToOwned::to_owned)
    };
    let first = new(ClaudeCode::new(None, None)).ok_or("no identifier")?;
    let second = new(ClaudeCode::new(None, None)).ok_or("no identifier")?;

    assert_eq!(uuid::Uuid::parse_str(&first)?.get_version_num(), 4);
    assert_ne!(first, second);
    Ok(())
}

#[test]
fn the_chosen_model_and_the_earlier_session_are_passed_on() {
    let agent = ClaudeCode::new(Some("haiku".to_owned()), None);

    let arguments = agent.arguments(&setup(Some(SESSION)));

    assert_eq!(after(&arguments, "--model"), Some("haiku"));
    assert_eq!(after(&arguments, "--resume"), Some(SESSION));
    assert!(!arguments.contains(&"--session-id".to_owned()));
}

#[test]
fn every_permission_mode_has_the_name_that_claude_code_knows() {
    for (mode, name) in [
        (PermissionMode::Default, "manual"),
        (PermissionMode::AcceptEdits, "acceptEdits"),
        (PermissionMode::Plan, "plan"),
        (PermissionMode::Auto, "auto"),
        (PermissionMode::DontAsk, "dontAsk"),
        (PermissionMode::BypassPermissions, "bypassPermissions"),
    ] {
        let arguments = ClaudeCode::new(None, Some(mode)).arguments(&setup(None));

        assert_eq!(after(&arguments, "--permission-mode"), Some(name));
    }
}

#[test]
fn a_message_becomes_one_line_of_input() -> TestResult {
    let message = "Say \"hi\"\nand stop.";

    let line = only_line(started().send(message))?;

    assert_eq!(
        line,
        json!({"type": "user", "message": {"role": "user", "content": message}})
    );
    Ok(())
}

#[test]
fn it_is_ready_when_claude_code_answers() -> TestResult {
    let mut agent = ClaudeCode::new(None, None);
    let arguments = agent.arguments(&setup(None));
    let session = after(&arguments, "--session-id").ok_or("no identifier")?;

    let request = only_line(agent.start(&setup(None)))?;
    assert_eq!(request["type"], "control_request");
    assert_eq!(request["request"]["subtype"], "initialize");
    let response = json!({"subtype": "success", "response": {}});
    let events = read(&mut agent, answer(&request, response));

    let session = session.to_owned();
    assert_eq!(events, [Event::Ready { session }]);
    Ok(())
}

#[test]
fn an_answer_to_another_request_does_not_make_it_ready() {
    let answer = json!({"type": "control_response",
        "response": {"subtype": "success", "request_id": "another"}});

    assert_eq!(read(&mut started(), answer), []);
}

#[test]
fn a_refused_start_is_reported() -> TestResult {
    let mut agent = ClaudeCode::new(None, None);
    let request = only_line(agent.start(&setup(Some(SESSION))))?;

    let response = json!({"subtype": "error", "error": "not signed in"});
    let events = read(&mut agent, answer(&request, response));

    let failed = Event::Failed("Claude Code did not start: not signed in".to_owned());
    assert_eq!(events, [failed]);
    Ok(())
}

#[test]
fn only_a_new_identifier_is_announced_again() {
    let mut agent = started();
    let cleared = "00000000-0000-4000-8000-000000000002";

    assert_eq!(read(&mut agent, init(SESSION, "default")), []);
    let events = read(&mut agent, init(cleared, "default"));

    let session = cleared.to_owned();
    assert_eq!(events, [Event::Ready { session }]);
    assert_eq!(read(&mut agent, init(cleared, "default")), []);
}

#[test]
fn another_permission_mode_than_asked_for_is_reported_once() {
    let mut agent = ClaudeCode::new(None, Some(PermissionMode::Auto));
    agent.start(&setup(Some(SESSION)));

    let events = read(&mut agent, init(SESSION, "default"));

    let message = "Claude Code runs in the permission mode default, not in auto".to_owned();
    assert_eq!(events, [Event::Failed(message)]);
    assert_eq!(read(&mut agent, init(SESSION, "default")), []);
}

#[test]
fn the_default_mode_is_reported_under_either_of_its_names() {
    for reported in ["default", "manual"] {
        let mut agent = ClaudeCode::new(None, Some(PermissionMode::Default));
        agent.start(&setup(Some(SESSION)));

        assert_eq!(read(&mut agent, init(SESSION, reported)), [], "{reported}");
    }
}

#[test]
fn a_mismatch_names_the_default_mode_as_claude_code_reports_it() {
    let mut agent = ClaudeCode::new(None, Some(PermissionMode::Default));
    agent.start(&setup(Some(SESSION)));

    let events = read(&mut agent, init(SESSION, "plan"));

    let message = "Claude Code runs in the permission mode plan, not in default".to_owned();
    assert_eq!(events, [Event::Failed(message)]);
}

#[test]
fn another_model_than_chosen_is_reported_once() {
    let mut agent = ClaudeCode::new(Some("claude-opus-4-1".to_owned()), None);
    agent.start(&setup(Some(SESSION)));

    let events = read(&mut agent, init(SESSION, "default"));

    let message = "Claude Code runs the model claude-opus-5-6, not claude-opus-4-1".to_owned();
    assert_eq!(events, [Event::Failed(message)]);
    assert_eq!(read(&mut agent, init(SESSION, "default")), []);
}

#[test]
fn another_name_for_the_chosen_model_is_not_reported() {
    for (chosen, reported) in [
        ("claude-opus-5-6", "claude-opus-5-6"),
        ("claude-opus-5-6[1m]", "claude-opus-5-6"),
        ("claude-opus-5-6", "claude-opus-5-6[1m]"),
        ("opus", "claude-opus-5-6"),
    ] {
        let mut agent = ClaudeCode::new(Some(chosen.to_owned()), None);
        agent.start(&setup(Some(SESSION)));
        let mut line = init(SESSION, "default");
        line["model"] = json!(reported);

        assert_eq!(read(&mut agent, line), [], "{chosen}");
    }
}

#[test]
fn a_request_from_claude_code_is_refused_at_once() -> TestResult {
    let request = json!({"type": "control_request", "request_id": "7",
        "request": {"subtype": "elicitation", "message": "Which one?"}});

    let step = started().receive(&request.to_string());

    let failed = "Claude Code asked for elicitation, which EvoMix cannot answer yet";
    assert_eq!(step.events, [Event::Failed(failed.to_owned())]);
    let [line] = step.lines.as_slice() else {
        return Err(format!("not one line: {:?}", step.lines).into());
    };
    let line: Value = serde_json::from_str(line)?;
    assert_eq!(line["type"], "control_response");
    assert_eq!(line["response"]["subtype"], "error");
    assert_eq!(line["response"]["request_id"], "7");
    assert!(line["response"]["error"].is_string());
    Ok(())
}
