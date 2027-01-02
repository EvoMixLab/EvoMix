//! Codex takes the names of its calls from the server of the model, which can use one again.

use evomix_host::Event;
use evomix_protocol::{Action, Grant};
use serde_json::{Value, json};

use super::inputs::{NO_PROGRAM, input};
use super::tools::{call, tool};
use super::withdrawn::withdrawn;
use super::{COMMAND, GO_ON, ONCE, TOOL, ask, begin_program, command, is_refused, only_approval};
use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{end_turn, item, ready};

const DOUBLE: &str = "Codex used one name for two requests, so an answer could reach the wrong one.\n\
    EvoMix refused both.";

fn ask_for_tool(talk: &mut Talk, id: u64, params: &Value) {
    talk.receive(&json!({"id": id, "method": TOOL, "params": params}).to_string());
}

/// Codex finds a waiting tool by its server and by the name of its call. So a person could allow a
/// harmless one, and Codex would run the other.
#[test]
fn two_tools_with_the_same_name_are_both_refused() -> TestResult {
    let (small, large) = (json!({"amount": 1}), json!({"amount": 1000}));
    let declined = |id: u64| json!({"id": id, "result": {"action": "decline", "content": null, "_meta": null}});
    let mut talk = ready()?;
    call(&mut talk, "item/started", "call-1", &small);
    ask_for_tool(&mut talk, 0, &tool(small.clone()));
    only_approval(&mut talk)?;

    call(&mut talk, "item/started", "call-1", &large);
    ask_for_tool(&mut talk, 1, &tool(large.clone()));

    assert_eq!(talk.take_lines()?, [declined(0), declined(1)]);
    assert_eq!(
        talk.take_events(),
        [withdrawn(0), Event::Failed(DOUBLE.to_owned())]
    );

    // Once one of them has ended, the answer can only reach the other.
    call(&mut talk, "item/completed", "call-1", &small);
    ask_for_tool(&mut talk, 2, &tool(large));
    only_approval(&mut talk)?;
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

/// Codex says which process it is if a command did not need a yes.
#[test]
fn an_input_for_another_process_than_the_known_one_is_refused() -> TestResult {
    let mut talk = ready()?;
    let begun = json!({"type": "commandExecution", "id": "call-1", "command": "cat",
        "processId": "7", "status": "inProgress"});
    item(&mut talk, "item/started", begun);
    assert_eq!(program(&mut talk)?, "cat");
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
