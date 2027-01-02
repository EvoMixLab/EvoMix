//! Codex takes the names of its calls from the server of the model, which can use one again.

use evomix_host::Event;
use evomix_protocol::{Action, Grant};
use serde_json::{Value, json};

use super::inputs::{NO_PROGRAM, input};
use super::tools::{call, tool};
use super::withdrawn::withdrawn;
use super::{
    COMMAND, GO_ON, ONCE, TOOL, ask, begin_program, command, is_refused, only_approval, with,
};
use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{end_turn, item, ready};

const DOUBLE: &str = "Codex used one name for two requests, so an answer could reach the wrong one.\n\
    EvoMix refused both.";

fn ask_for_tool(talk: &mut Talk, id: u64, params: &Value) {
    talk.receive(&json!({"id": id, "method": TOOL, "params": params}).to_string());
}

/// Codex finds a waiting tool by its server and by the name of its call. So a person could allow a
/// harmless one, and Codex would run the other. If both have the same input, this could be a third one.
#[test]
fn two_tools_with_the_same_name_are_both_refused() -> TestResult {
    let small = json!({"amount": 1});
    let declined = |id: u64| json!({"id": id, "result": {"action": "decline", "content": null, "_meta": null}});
    for second in [json!({"amount": 1000}), small.clone()] {
        let mut talk = ready()?;
        call(&mut talk, "item/started", "call-1", &small);
        ask_for_tool(&mut talk, 0, &tool(small.clone()));
        only_approval(&mut talk)?;

        call(&mut talk, "item/started", "call-1", &second);
        ask_for_tool(&mut talk, 1, &tool(second.clone()));

        assert_eq!(talk.take_lines()?, [declined(0), declined(1)], "{second}");
        assert_eq!(
            talk.take_events(),
            [withdrawn(0), Event::Failed(DOUBLE.to_owned())]
        );

        // Once one of them has ended, the answer can only reach the other.
        call(&mut talk, "item/completed", "call-1", &small);
        ask_for_tool(&mut talk, 2, &tool(second));
        only_approval(&mut talk)?;
    }
    Ok(())
}

/// Codex keeps the tools of two servers apart.
#[test]
fn a_tool_of_another_server_can_have_the_same_name() -> TestResult {
    let mut talk = ready()?;
    let other = json!({"type": "mcpToolCall", "id": "call-1", "server": "shop", "tool": "add",
        "status": "inProgress", "arguments": {"amount": 1000}});
    item(&mut talk, "item/started", other);
    let input = json!({"amount": 1});
    call(&mut talk, "item/started", "call-1", &input);
    ask_for_tool(&mut talk, 0, &tool(input));
    assert_eq!(only_approval(&mut talk)?.grants, [Grant::SameTool]);
    Ok(())
}

fn end_program(talk: &mut Talk, command: &str) {
    let ended = json!({"type": "commandExecution", "id": "call-1", "command": command,
        "status": "completed"});
    item(talk, "item/completed", ended);
}

/// Codex wants to type into the program of `call-1`, which has this process.
fn ask_for_input(talk: &mut Talk, process: u64) {
    talk.take_events();
    let line = format!("write_stdin --session-id {process} a");
    ask(talk, 0, COMMAND, input(&line));
}

/// The program that gets the text, as the person sees it. Then the request is refused.
fn program(talk: &mut Talk) -> TestResult<String> {
    ask_for_input(talk, 7);
    let action = only_approval(talk)?.action;
    talk.answer("0", &GO_ON);
    talk.take_lines()?;
    match action {
        Action::Input { program, .. } => Ok(program),
        action => Err(format!("an input, not {action:?}").into()),
    }
}

#[test]
fn a_program_is_known_again_once_only_it_has_the_name() -> TestResult {
    let mut talk = ready()?;
    begin_program(&mut talk, "cat");
    end_turn(&mut talk, "turn-1");
    begin_program(&mut talk, "ssh one");
    end_program(&mut talk, "ssh one");
    assert_eq!(program(&mut talk)?, "cat");

    begin_program(&mut talk, "ssh two");
    ask_for_input(&mut talk, 7);
    is_refused(&mut talk, NO_PROGRAM)
}

/// The end of one of them says nothing about the other.
#[test]
fn two_programs_with_the_same_words_are_still_two() -> TestResult {
    let mut talk = ready()?;
    begin_program(&mut talk, "ssh one");
    end_turn(&mut talk, "turn-1");
    begin_program(&mut talk, "ssh one");
    assert_eq!(program(&mut talk)?, "ssh one", "whichever it is");

    end_program(&mut talk, "ssh one");
    begin_program(&mut talk, "cat");
    ask_for_input(&mut talk, 7);
    is_refused(&mut talk, NO_PROGRAM)?;

    end_program(&mut talk, "cat");
    assert_eq!(program(&mut talk)?, "ssh one");
    Ok(())
}

/// A person allows this command of `call-1`.
fn allow(talk: &mut Talk, line: &str) -> TestResult {
    ask(talk, 0, COMMAND, command(line));
    talk.answer("0", &ONCE);
    talk.take_lines()?;
    Ok(())
}

/// Codex leaves out the beginning of a second command with the same name in one turn, but not its end.
#[test]
fn a_second_program_is_known_from_its_request() -> TestResult {
    let mut talk = ready()?;
    begin_program(&mut talk, "cat");
    allow(&mut talk, "cat")?;
    allow(&mut talk, "ssh example.org")?;
    ask_for_input(&mut talk, 7);
    is_refused(&mut talk, NO_PROGRAM)?;

    end_program(&mut talk, "ssh example.org");
    assert_eq!(program(&mut talk)?, "cat");
    Ok(())
}

/// The rules of a company want a person to decide on this command of `call-1`. Codex gives such a request an
/// identifier of its own.
fn wanted_by_a_company(line: &str, approval: &str) -> Value {
    let wanted = with(command(line), "kind", json!("humanCommand"));
    with(wanted, "approvalId", json!(approval))
}

/// Only after the yes, Codex reports that the command begins, and leaves that out too if another one with the
/// same name runs.
#[test]
fn a_program_that_a_company_has_to_allow_is_known_from_its_request() -> TestResult {
    let line = "ssh example.org";
    let wanted = wanted_by_a_company(line, "a1");
    let mut talk = ready()?;
    begin_program(&mut talk, "cat");
    ask(&mut talk, 0, COMMAND, wanted.clone());
    talk.answer("0", &ONCE);
    talk.take_lines()?;
    ask_for_input(&mut talk, 7);
    is_refused(&mut talk, NO_PROGRAM)?;
    end_program(&mut talk, "cat");
    assert_eq!(program(&mut talk)?, line);
    end_program(&mut talk, line);

    ask(&mut talk, 0, COMMAND, wanted);
    talk.answer("0", &ONCE);
    talk.take_lines()?;
    begin_program(&mut talk, line);
    assert_eq!(program(&mut talk)?, line);
    end_program(&mut talk, line);
    begin_program(&mut talk, "cat");
    assert_eq!(program(&mut talk)?, "cat", "nothing else has this name");
    Ok(())
}

/// It never begins, and Codex does not say so.
#[test]
fn a_program_that_was_refused_does_not_keep_its_name() -> TestResult {
    let mut talk = ready()?;
    ask(&mut talk, 0, COMMAND, wanted_by_a_company("ssh one", "a1"));
    talk.answer("0", &GO_ON);
    talk.take_lines()?;
    ask(&mut talk, 1, COMMAND, wanted_by_a_company("ssh two", "a2"));
    end_turn(&mut talk, "turn-1");

    begin_program(&mut talk, "cat");
    assert_eq!(program(&mut talk)?, "cat");
    Ok(())
}

/// Codex hides what tells them apart when it reports that one of them begins.
#[test]
fn two_programs_that_differ_in_a_secret_have_the_same_words() -> TestResult {
    let reported = "psql password=[REDACTED_SECRET] shop";
    let mut talk = ready()?;
    for (id, secret) in [(1, "12345678"), (2, "87654321")] {
        let line = format!("psql password={secret} shop");
        let wanted = wanted_by_a_company(&line, secret);
        ask(&mut talk, id, COMMAND, wanted);
    }
    talk.answer("2", &ONCE);
    talk.take_lines()?;
    begin_program(&mut talk, reported);
    assert_eq!(program(&mut talk)?, reported);
    Ok(())
}

/// Codex hides the secrets of a command when it reports it, but not when it asks for it.
#[test]
fn a_program_with_secrets_is_the_one_that_was_asked_for() -> TestResult {
    let reported = "psql password=[REDACTED_SECRET] -v key=[REDACTED_SECRET] shop";
    let mut talk = ready()?;
    begin_program(&mut talk, reported);
    allow(&mut talk, "psql password=12345678 -v key=sk-1 shop")?;
    assert_eq!(program(&mut talk)?, reported);

    end_program(&mut talk, reported);
    begin_program(&mut talk, "cat");
    assert_eq!(program(&mut talk)?, "cat");
    Ok(())
}

#[test]
fn two_programs_with_the_same_secret_are_both_known() -> TestResult {
    let (real, reported) = (
        "psql password=12345678 shop",
        "psql password=[REDACTED_SECRET] shop",
    );
    let mut talk = ready()?;
    begin_program(&mut talk, reported);
    allow(&mut talk, real)?;
    allow(&mut talk, real)?;
    for _ in 0..2 {
        assert_eq!(program(&mut talk)?, reported);
        end_program(&mut talk, reported);
    }
    begin_program(&mut talk, "cat");
    assert_eq!(program(&mut talk)?, "cat");
    Ok(())
}

/// Nothing but the secrets is hidden.
#[test]
fn a_program_with_a_hidden_secret_is_not_every_longer_one() -> TestResult {
    let (one, other) = (
        "mysql --password=[REDACTED_SECRET]",
        "mysql --password=[REDACTED_SECRET] -h shop",
    );
    let mut talk = ready()?;
    begin_program(&mut talk, one);
    end_turn(&mut talk, "turn-1");
    begin_program(&mut talk, other);
    ask_for_input(&mut talk, 7);
    is_refused(&mut talk, NO_PROGRAM)?;
    end_program(&mut talk, other);
    assert_eq!(program(&mut talk)?, one);

    allow(&mut talk, "mysql --password=12345678 -h shop")?;
    ask_for_input(&mut talk, 7);
    is_refused(&mut talk, NO_PROGRAM)?;
    end_program(&mut talk, other);
    assert_eq!(program(&mut talk)?, one);
    Ok(())
}

/// Codex says which process it is if a command did not need a yes.
#[test]
fn a_known_process_tells_programs_with_the_same_name_apart() -> TestResult {
    let cat = |status: &str| {
        json!({"type": "commandExecution", "id": "call-1", "command": "cat", "processId": "7",
            "status": status})
    };
    let mut talk = ready()?;
    item(&mut talk, "item/started", cat("inProgress"));
    assert_eq!(program(&mut talk)?, "cat");
    ask_for_input(&mut talk, 8);
    is_refused(&mut talk, NO_PROGRAM)?;

    begin_program(&mut talk, "ssh one");
    assert_eq!(program(&mut talk)?, "cat");
    ask_for_input(&mut talk, 8);
    let action = only_approval(&mut talk)?.action;
    let is_ssh = matches!(&action, Action::Input { program, .. } if program == "ssh one");
    assert!(is_ssh, "{action:?}");
    talk.answer("0", &GO_ON);
    talk.take_lines()?;

    begin_program(&mut talk, "cat");
    item(&mut talk, "item/completed", cat("completed"));
    ask_for_input(&mut talk, 8);
    is_refused(&mut talk, NO_PROGRAM)
}

/// A second program that did not need a yes shows only when it ends.
#[test]
fn the_end_of_a_command_that_nobody_has_heard_of_ends_no_other() -> TestResult {
    let mut talk = ready()?;
    begin_program(&mut talk, "cat");
    end_program(&mut talk, "ls");
    assert_eq!(program(&mut talk)?, "cat");
    Ok(())
}
