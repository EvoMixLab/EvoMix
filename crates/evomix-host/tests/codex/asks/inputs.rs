//! Codex types into a program that it has started.

use evomix_host::{ApprovalMode, Event};
use evomix_protocol::{Action, Request};
use serde_json::{Value, json};

use super::recorded::{OUTSIDE, asks, command};
use super::{
    COMMAND, END, GO_ON, ONCE, answers, approval, ask, ask_in, asked, begin_program, detail,
    is_refused, only_approval, request, with,
};
use crate::TestResult;
use crate::recorded::with_approval;
use crate::replay::Talk;
use crate::thread::{end_turn, item, notify, ready};

pub(super) const NO_PROGRAM: &str = "Codex asked without saying what it wants to do.\nEvoMix refused it.\n\
    Codex has not said which program gets this text.";

/// An input as Codex 0.179.0 asks for it, for the program of `call-1`.
pub(super) fn input(line: &str) -> Value {
    json!({"kind": "writeStdin", "approvalId": "call-2", "environmentId": "local",
        "command": line, "cwd": "/work", "availableDecisions": ["accept", "cancel"],
        "commandActions": [{"type": "unknown", "command": "x"}]})
}

fn types(text: &str, program: &str) -> Action {
    Action::Input {
        text: text.to_owned(),
        program: program.to_owned(),
    }
}

/// Codex has started `cat`, and nobody has read about it yet.
fn with_cat() -> TestResult<Talk> {
    let mut talk = ready()?;
    begin_program(&mut talk, "/bin/zsh -lc cat");
    talk.take_events();
    Ok(talk)
}

#[test]
fn an_input_is_asked_for_with_its_program() -> TestResult {
    let mut talk = ready()?;
    begin_program(&mut talk, "/bin/zsh -lc 'npm init'");
    talk.take_events();

    let params = with(
        input("write_stdin --session-id 7 'yes\n'"),
        "reason",
        json!("The terminal is outside of the sandbox."),
    );
    ask(&mut talk, 0, COMMAND, params);

    let mut approval = approval(types("yes\n", "npm init"), Vec::new());
    approval.details = vec![detail("cwd", "/work")];
    let expected = Request {
        call: Some("call-1".to_owned()),
        reason: Some("The terminal is outside of the sandbox.".to_owned()),
        ..request(approval)
    };
    assert_eq!(talk.take_events(), [asked(0, expected)]);
    Ok(())
}

#[test]
fn every_answer_to_an_input_has_its_line() -> TestResult {
    let decided = |word| json!({"id": 0, "result": {"decision": word}});
    answers(
        |talk| {
            begin_program(talk, "cat");
            ask(talk, 0, COMMAND, input("write_stdin --session-id 7 a"));
        },
        [
            (ONCE, decided("accept")),
            (END, decided("cancel")),
            (GO_ON, decided("decline")),
        ],
    )
}

#[test]
fn the_text_is_what_the_program_gets() -> TestResult {
    for (words, text) in [
        ("a", "a"),
        ("'a b'", "a b"),
        (r#""it's\n""#, r"it's\n"),
        ("'\u{3}'", "\u{3}"),
        ("'one\ntwo\n'", "one\ntwo\n"),
        ("''", ""),
    ] {
        let mut talk = with_cat()?;
        let line = format!("write_stdin --session-id 7 {words}");
        ask(&mut talk, 0, COMMAND, input(&line));
        let action = only_approval(&mut talk)?.action;
        assert_eq!(action, types(text, "cat"), "{words}");
    }
    Ok(())
}

/// Codex can go on with a program in a later turn.
#[test]
fn a_program_is_known_until_it_has_ended() -> TestResult {
    let line = "write_stdin --session-id 7 a";
    for status in ["completed", "interrupted"] {
        let mut talk = with_cat()?;
        let over = json!({"threadId": "mine", "turn": {"id": "turn-1", "status": status}});
        notify(&mut talk, "turn/completed", over);
        talk.take_events();
        ask_in(&mut talk, "mine", "turn-2", 0, COMMAND, input(line));
        let action = only_approval(&mut talk)?.action;
        assert_eq!(action, types("a", "cat"), "{status}");
    }

    let mut talk = with_cat()?;
    let ended = json!({"type": "commandExecution", "id": "call-1",
        "command": "/bin/zsh -lc cat", "status": "completed"});
    item(&mut talk, "item/completed", ended);
    talk.take_events();
    ask(&mut talk, 0, COMMAND, input(line));
    is_refused(&mut talk, NO_PROGRAM)
}

/// Codex takes the names of its calls from the server of the model, which can use one again.
#[test]
fn an_input_for_one_of_two_programs_with_the_same_name_is_refused() -> TestResult {
    let mut talk = with_cat()?;
    end_turn(&mut talk, "turn-1");
    begin_program(&mut talk, "/bin/zsh -lc 'ssh example.org'");
    talk.take_events();
    ask(&mut talk, 0, COMMAND, input("write_stdin --session-id 7 a"));
    is_refused(&mut talk, NO_PROGRAM)
}

#[test]
fn the_programs_of_a_subagent_are_its_own() -> TestResult {
    let mut talk = with_cat()?;
    let call = json!({"type": "commandExecution", "id": "call-1", "command": "npm init",
        "status": "inProgress"});
    let params = json!({"threadId": "other", "turnId": "turn-7", "item": call});
    notify(&mut talk, "item/started", params);

    let line = "write_stdin --session-id 7 a";
    ask_in(&mut talk, "other", "turn-7", 0, COMMAND, input(line));
    talk.receive(r#"{"id":"other","result":{"thread":{"agentNickname":"Pauli"}}}"#);
    assert_eq!(only_approval(&mut talk)?.action, types("a", "npm init"));
    Ok(())
}

#[test]
fn an_input_that_cannot_be_read_is_refused() -> TestResult {
    for line in [
        "write_stdin --session-id 7",
        "write_stdin --session-id 7 a b",
        "write_stdin --session 7 a",
        "send_keys --session-id 7 a",
        "write_stdin --session-id 7 'a",
        "",
    ] {
        let mut talk = with_cat()?;
        ask(&mut talk, 0, COMMAND, input(line));
        is_refused(
            &mut talk,
            "Codex asked without saying what it wants to do.\nEvoMix refused it.\n\
             EvoMix cannot read its `command`.",
        )?;
    }
    Ok(())
}

/// Like the other recordings of a real Codex 0.179.0 with a stand-in for its model.
#[test]
fn text_for_a_running_program_is_allowed_and_refused() -> TestResult {
    let mut talk = Talk::start(with_approval(ApprovalMode::Auto), None, None);

    let events = talk.replay(include_str!("../recordings/inputs.txt"))?;

    let why = "Send input to an existing terminal. This terminal was launched outside the \
        sandbox, bypassing any managed network proxy. The cwd is its launch directory; the \
        terminal's current directory and state may have changed.";
    let types = |id, text| {
        let mut approval = approval(types(text, "cat"), Vec::new());
        approval.details = vec![detail("cwd", "/work")];
        asks(id, "call-1-0", Some(why), approval)
    };
    let expected = [
        crate::recorded::ready("00000000-0000-7000-8000-000000000100"),
        crate::recorded::started("call-1-0", "shell", "/bin/zsh -lc cat"),
        asks(0, "call-1-0", Some(OUTSIDE), command("cat", Vec::new())),
        types(1, "hello\n"),
        types(2, "again\n"),
        Event::Text("Done.".to_owned()),
        Event::Waiting,
        // The program still runs in the next turn. This refusal ends it.
        types(3, "\u{3}"),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}
