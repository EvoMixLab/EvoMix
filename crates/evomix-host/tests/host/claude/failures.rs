//! What Claude Code writes when something goes wrong, or when a hook of the person steps in.

use evomix_host::{ClaudeCode, Event};
use serde_json::{Value, json};

use super::turns::{USED, assistant, message_start, piece, result, stream};
use super::{SESSION, init, read, started};

/// An agent in the middle of a turn.
fn working() -> ClaudeCode {
    let mut agent = started();
    read(&mut agent, init(SESSION, "default"));
    agent
}

/// The text that Claude Code writes instead of an answer.
fn error(text: &str) -> Value {
    let mut line = assistant("m1", json!({"type": "text", "text": text}));
    line["error"] = json!("rate_limit");
    line
}

fn failed(message: &str) -> Event {
    Event::Failed(message.to_owned())
}

#[test]
fn an_error_ends_the_turn_and_not_the_session() {
    let mut agent = working();
    let message = "API Error: 429";
    let end = result("success", true, json!({"result": message}));

    assert_eq!(read(&mut agent, error(message)), [failed(message)]);
    assert_eq!(read(&mut agent, end), [USED, Event::Waiting]);
}

#[test]
fn an_error_that_no_line_announced_is_reported_at_the_end() {
    let mut agent = working();
    let end = || result("success", true, json!({"result": "API Error: 429"}));
    let expected = [failed("API Error: 429"), USED, Event::Waiting];

    assert_eq!(read(&mut agent, end()), expected);

    // The turn before must not hide it.
    read(&mut agent, init(SESSION, "default"));
    read(&mut agent, error("API Error: 429"));
    read(&mut agent, end());
    read(&mut agent, init(SESSION, "default"));
    assert_eq!(read(&mut agent, end()), expected);
}

#[test]
fn an_error_without_a_message_is_named() {
    for (fields, message) in [
        (json!({"errors": ["too many", "turns"]}), "too many\nturns"),
        (json!({"errors": [], "result": "Too many"}), "Too many"),
        (json!({"errors": [], "result": ""}), "error_max_turns"),
        (json!({}), "error_max_turns"),
    ] {
        let events = read(&mut working(), result("error_max_turns", true, fields));

        assert_eq!(events, [failed(message), USED, Event::Waiting]);
    }
}

#[test]
fn an_error_without_a_kind_is_no_answer() {
    let mut agent = working();
    let message = "The model's tool call could not be parsed (retry also failed).";
    let mut line = assistant("m1", json!({"type": "text", "text": message}));
    line["is_api_error_message"] = json!(true);
    let end = result("success", true, json!({"result": message}));

    assert_eq!(read(&mut agent, line), [failed(message)]);
    assert_eq!(read(&mut agent, end), [USED, Event::Waiting]);
}

#[test]
fn the_answer_is_not_mistaken_for_the_error_beside_it() {
    let message = "Auto mode could not check some actions Claude tried, so they did not run: Bash.";
    let end = json!({"result": "The work is finished.", "errors": [message]});

    let events = read(&mut working(), result("success", true, end));

    assert_eq!(events, [failed(message), USED, Event::Waiting]);
}

#[test]
fn an_error_beside_one_that_was_reported_is_not_lost() {
    let mut agent = working();
    let end = json!({"result": "API Error: 429", "errors": ["Bash did not run"]});

    read(&mut agent, error("API Error: 429"));
    let events = read(&mut agent, result("success", true, end));

    assert_eq!(events, [failed("Bash did not run"), USED, Event::Waiting]);
}

/// The last line of a message that broke off. Claude Code drops its blocks from `first` on.
fn broken_off(first: u64) -> Value {
    let mut line = stream(json!({"type": "message_stop"}));
    line["abandoned_blocks"] = json!({"api_message_id": "m1", "from_block_index": first});
    line
}

#[test]
fn an_answer_that_breaks_off_is_reported() {
    let message = "The answer broke off. If Claude Code tries again, the text above can come twice";
    let mut agent = working();
    read(&mut agent, message_start("m1"));
    let mut second_block = piece("Paris is ");
    second_block["event"]["index"] = json!(1);
    read(&mut agent, second_block);

    for first in [0, 1] {
        assert_eq!(read(&mut agent, broken_off(first)), [failed(message)]);
    }
}

#[test]
fn a_break_that_costs_no_text_is_not_reported() {
    let mut agent = working();
    read(&mut agent, message_start("m1"));
    read(&mut agent, piece("A whole paragraph."));
    assert_eq!(read(&mut agent, broken_off(1)), []);

    read(&mut agent, message_start("m2"));
    assert_eq!(read(&mut agent, broken_off(0)), []);
}

#[test]
fn a_warning_is_reported() {
    let message = "Model \"sonnet\" is restricted by your organization's settings.";
    let notice = json!({"type": "system", "subtype": "informational", "content": message,
        "level": "warning"});

    assert_eq!(read(&mut working(), notice), [failed(message)]);
}

#[test]
fn a_message_that_a_hook_blocks_is_reported_with_the_reason() {
    let mut agent = working();
    let message = "UserPromptSubmit operation blocked by hook:\nno work today";
    let notice = json!({"type": "system", "subtype": "informational", "content": message,
        "level": "warning", "prevent_continuation": true});
    let end = json!({"type": "result", "subtype": "success", "is_error": false,
        "result": message, "model_usage_since_last_result": {}});

    assert_eq!(read(&mut agent, notice), [failed(message)]);
    assert_eq!(read(&mut agent, end), [Event::Waiting]);
}

#[test]
fn a_switch_to_another_model_is_reported() {
    for (subtype, message) in [
        ("model_refusal_fallback", "Flagged. Switched to Opus 4.8."),
        ("model_fallback", "Switched to Sonnet 5.6."),
        ("model_consent_fallback", "Fable 5 requires usage credits."),
    ] {
        let notice = json!({"type": "system", "subtype": subtype, "content": message});

        assert_eq!(read(&mut working(), notice), [failed(message)], "{subtype}");
    }
}

#[test]
fn a_turn_that_a_hook_ends_early_says_so() {
    let message =
        "A Claude Code hook ended this turn early, and Claude Code does not say which one or why";
    for reason in ["hook_stopped", "tool_deferred"] {
        let end = json!({"result": "", "terminal_reason": reason});

        let events = read(&mut working(), result("success", false, end));

        assert_eq!(events, [failed(message), USED, Event::Waiting], "{reason}");
    }
}

#[test]
fn a_hook_that_stops_a_finished_turn_is_no_failure() {
    let end = json!({"result": "Done.", "terminal_reason": "stop_hook_prevented"});

    let events = read(&mut working(), result("success", false, end));

    assert_eq!(events, [USED, Event::Waiting]);
}

#[test]
fn an_unknown_session_to_resume_is_reported_without_waiting() {
    let message = "No conversation found with session ID: 9";
    let line = json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
        "errors": [message], "usage": {"input_tokens": 0, "output_tokens": 0}});

    assert_eq!(read(&mut started(), line), [failed(message)]);
}
