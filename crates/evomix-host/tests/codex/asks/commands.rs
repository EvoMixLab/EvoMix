use evomix_host::Event;
use evomix_protocol::{Action, Detail, Grant, Request};
use serde_json::json;

use super::{
    COMMAND, approval, ask, asked, begin_command, command, decisions, is_refused, only_approval,
    request, with,
};
use crate::TestResult;
use crate::answers::say;
use crate::replay::Talk;
use crate::thread::{ready, text};

fn runs(command: &str, shell: Option<&str>) -> Action {
    Action::Command {
        command: command.to_owned(),
        folder: "/work".to_owned(),
        shell: shell.map(ToOwned::to_owned),
        rights: Vec::new(),
    }
}

fn same_command() -> Vec<Grant> {
    let folder = Some("/work".to_owned());
    vec![Grant::SameCommand { folder }]
}

#[test]
fn a_command_is_asked_for_with_the_call_that_waits() -> TestResult {
    let mut talk = ready()?;
    begin_command(&mut talk);
    talk.take_events();

    let params = with(
        command("/bin/zsh -lc 'npm test'"),
        "reason",
        json!("To test it"),
    );
    ask(&mut talk, 0, COMMAND, params);

    let expected = Request {
        call: Some("call-1".to_owned()),
        reason: Some("To test it".to_owned()),
        ..request(approval(runs("npm test", Some("/bin/zsh")), same_command()))
    };
    assert_eq!(talk.take_events(), [asked(0, expected)]);
    assert!(talk.take_lines()?.is_empty(), "Codex waits");
    Ok(())
}

#[test]
fn every_answer_to_a_command_has_its_line() -> TestResult {
    decisions(|talk| ask(talk, 0, COMMAND, command("ls")))
}

/// Older versions of Codex do not say what kind it is.
#[test]
fn without_a_kind_it_is_a_command() -> TestResult {
    let mut talk = ready()?;
    ask(
        &mut talk,
        0,
        COMMAND,
        json!({"command": "ls", "cwd": "/work"}),
    );
    let expected = approval(runs("ls", None), same_command());
    assert_eq!(only_approval(&mut talk)?, expected);
    Ok(())
}

#[test]
fn a_command_that_a_company_wants_to_decide_on_has_no_grant() -> TestResult {
    let mut talk = ready()?;
    let params = with(command("ls"), "kind", json!("humanCommand"));
    ask(&mut talk, 0, COMMAND, params);
    assert_eq!(
        only_approval(&mut talk)?,
        approval(runs("ls", None), Vec::new())
    );
    Ok(())
}

#[test]
fn the_shell_is_taken_off_only_if_nothing_gets_lost() -> TestResult {
    let zsh = Some("/bin/zsh");
    let cases = [
        ("/bin/zsh -lc 'a && b | c'", "a && b | c", zsh),
        (
            r#"/bin/bash -lc "echo it's""#,
            "echo it's",
            Some("/bin/bash"),
        ),
        ("/bin/zsh -lc ls", "ls", zsh),
        ("/bin/zsh -lc 'one\ntwo'", "one\ntwo", zsh),
    ];
    let whole = [
        // Codex joins its words in one way only, so this is no line of its own.
        "/bin/zsh  -lc 'ls'",
        "/bin/zsh -lc 'ls'",
        "/bin/zsh -c 'a b'",
        "/bin/zsh -lc 'a b' c",
        "/bin/zsh -lc",
        // The name would hide where this program is.
        "/tmp/zsh -lc 'a b'",
        "zsh -lc 'a b'",
        "npm run 'a b'",
        "echo 'never closed",
        "",
    ];
    let whole = whole.map(|line| (line, line, None));
    for (line, expected, shell) in cases.into_iter().chain(whole) {
        let mut talk = ready()?;
        ask(&mut talk, 0, COMMAND, command(line));
        let action = only_approval(&mut talk)?.action;
        assert_eq!(action, runs(expected, shell), "{line}");
    }
    Ok(())
}

#[test]
fn what_evomix_does_not_know_is_a_detail() -> TestResult {
    let mut talk = ready()?;
    let mut params = with(command("ls"), "environmentId", json!("cloud-7"));
    params["asRoot"] = json!(true);
    params["host"] = json!("example.com");
    params["approvalId"] = json!("a1");
    params["isBlocking"] = json!(true);
    params["empty"] = json!(null);
    ask(&mut talk, 0, COMMAND, params);
    let detail = |name: &str, value: &str| Detail {
        name: name.to_owned(),
        value: value.to_owned(),
    };
    let expected = [
        detail("environmentId", "cloud-7"),
        detail("asRoot", "true"),
        detail("host", "example.com"),
    ];
    assert_eq!(only_approval(&mut talk)?.details, expected);
    Ok(())
}

#[test]
fn a_command_that_cannot_be_shown_is_refused() -> TestResult {
    let says_nothing = "Codex asked without saying what it wants to do.\nEvoMix refused it.";
    let mut lost = command("ls");
    lost["cwd"] = json!(null);
    for (params, missing) in [
        (json!({}), "The request has no `command`."),
        (lost, "The request has no `cwd`."),
        (
            with(command("ls"), "command", json!(["ls"])),
            "EvoMix cannot read its `command`: invalid type: sequence, expected a string",
        ),
    ] {
        let mut talk = ready()?;
        ask(&mut talk, 0, COMMAND, params);
        is_refused(&mut talk, &format!("{says_nothing}\n{missing}"))?;
    }

    let mut talk = ready()?;
    ask(
        &mut talk,
        0,
        COMMAND,
        with(command("ls"), "kind", json!("robot")),
    );
    let unknown = "Codex asked for something that EvoMix cannot show.\nEvoMix refused it.\n\
        item/commandExecution/requestApproval of the kind robot";
    is_refused(&mut talk, unknown)?;

    ask(&mut talk, 0, COMMAND, command(&"x".repeat(32 << 20)));
    let too_big = "Codex asked for something that is too big to show.\nEvoMix refused it.";
    is_refused(&mut talk, too_big)
}

/// How the text of Codex goes on after a request that came in the middle of an answer.
fn text_after(between: fn(&mut Talk)) -> TestResult<Vec<Event>> {
    let mut talk = ready()?;
    say(&mut talk, "message-1", "One.");
    between(&mut talk);
    talk.take_events();
    say(&mut talk, "message-2", "Two.");
    Ok(talk.take_events())
}

#[test]
fn a_request_with_a_row_of_its_own_ends_an_answer() -> TestResult {
    let events = text_after(|talk| ask(talk, 0, COMMAND, command("ls")))?;
    assert_eq!(events, [text("Two.")]);

    let events = text_after(|talk| {
        ask(talk, 0, COMMAND, command("ls"));
        talk.answer("0", &super::ONCE);
    })?;
    assert_eq!(events, [text("Two.")]);
    Ok(())
}

#[test]
fn a_request_in_the_row_of_its_call_does_not_end_an_answer() -> TestResult {
    let mut talk = ready()?;
    begin_command(&mut talk);
    say(&mut talk, "message-1", "One.");
    ask(&mut talk, 0, COMMAND, command("ls"));
    talk.take_events();
    say(&mut talk, "message-2", "Two.");
    assert_eq!(talk.take_events(), [text("\n\nTwo.")]);
    Ok(())
}
