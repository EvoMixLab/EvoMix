//! How a turn ends and what is still open when it does.

use serde_json::{Value, json};

use crate::claude_pty::turn::{Interrupt, StopFailure, Turn, TurnEnd};

fn stop_failure(value: Value) -> StopFailure {
    match serde_json::from_value(value) {
        Ok(failure) => failure,
        Err(error) => panic!("stop failure: {error}"),
    }
}

fn interrupt(value: Value) -> Interrupt {
    match serde_json::from_value(value) {
        Ok(interrupt) => interrupt,
        Err(error) => panic!("interrupt: {error}"),
    }
}

#[test]
fn a_stop_ends_the_turn_normally() {
    let mut turn = Turn::default();

    assert_eq!(turn.stop(), TurnEnd::EndTurn);
}

#[test]
fn the_output_token_limit_ends_the_turn_with_max_tokens() {
    let mut turn = Turn::default();
    let failure = stop_failure(json!({"error": "max_output_tokens",
        "error_details": "response exceeded the maximum", "last_assistant_message": "Half an"}));

    assert_eq!(turn.stop_failure(&failure), TurnEnd::MaxTokens);
}

#[test]
fn another_failure_goes_up_with_its_kind_and_the_last_words() {
    let mut turn = Turn::default();

    // `detail` is what Claude Code adds about the error, or else the error text it shows.
    let both = stop_failure(json!({"error": "rate_limit",
        "error_details": "429 Too Many Requests", "last_assistant_message": "API Error: Rate limit reached"}));
    assert_eq!(
        turn.stop_failure(&both),
        TurnEnd::Failed {
            kind: "rate_limit".to_owned(),
            detail: Some("429 Too Many Requests".to_owned()),
        }
    );

    let shown = stop_failure(json!({"error": "rate_limit",
        "last_assistant_message": "API Error: Rate limit reached"}));
    assert_eq!(
        turn.stop_failure(&shown),
        TurnEnd::Failed {
            kind: "rate_limit".to_owned(),
            detail: Some("API Error: Rate limit reached".to_owned()),
        }
    );

    let details = stop_failure(json!({"error": "server_error",
        "error_details": "API Error: 500", "last_assistant_message": ""}));
    assert_eq!(
        turn.stop_failure(&details),
        TurnEnd::Failed {
            kind: "server_error".to_owned(),
            detail: Some("API Error: 500".to_owned()),
        }
    );

    let bare = stop_failure(json!({"error": "unknown"}));
    assert_eq!(
        turn.stop_failure(&bare),
        TurnEnd::Failed {
            kind: "unknown".to_owned(),
            detail: None,
        }
    );
}

#[test]
fn a_cancel_on_its_way_turns_every_ending_into_cancelled() {
    let mut turn = Turn::default();
    turn.start();
    turn.cancel();
    assert!(turn.cancelling());

    assert_eq!(turn.stop(), TurnEnd::Cancelled { rewind: false });
    for error in ["rate_limit", "max_output_tokens", "authentication_failed"] {
        let failure = stop_failure(json!({"error": error}));
        assert_eq!(
            turn.stop_failure(&failure),
            TurnEnd::Cancelled { rewind: false },
            "{error}"
        );
    }
    let denied = interrupt(json!({"reason": "permission_denied"}));
    assert_eq!(
        turn.interrupt(&denied),
        TurnEnd::Cancelled { rewind: false }
    );
}

#[test]
fn an_interrupt_without_a_cancel_says_why_it_happened() {
    let mut turn = Turn::default();
    let cases = [
        (
            json!({"source": "user", "via": "terminal", "reason": "stop"}),
            TurnEnd::Cancelled { rewind: false },
        ),
        (
            json!({"source": "system", "reason": "permission_denied"}),
            TurnEnd::Refusal,
        ),
        (
            json!({"source": "user", "reason": "rewind"}),
            TurnEnd::Cancelled { rewind: true },
        ),
        (
            json!({"reason": "something new"}),
            TurnEnd::Cancelled { rewind: false },
        ),
        (json!({}), TurnEnd::Cancelled { rewind: false }),
    ];
    for (line, expected) in cases {
        assert_eq!(turn.interrupt(&interrupt(line.clone())), expected, "{line}");
    }
}

#[test]
fn an_interrupt_keeps_who_caused_it() {
    let parsed = interrupt(json!({"source": "user", "via": "terminal", "reason": "stop"}));

    assert_eq!(parsed.source.as_deref(), Some("user"));
    assert_eq!(parsed.via.as_deref(), Some("terminal"));
    assert_eq!(parsed.reason.as_deref(), Some("stop"));
}

#[test]
fn a_rewind_is_flagged_even_when_a_cancel_is_on_its_way() {
    let mut turn = Turn::default();
    turn.cancel();

    let rewind = interrupt(json!({"reason": "rewind"}));

    assert_eq!(turn.interrupt(&rewind), TurnEnd::Cancelled { rewind: true });
}

#[test]
fn a_new_prompt_forgets_the_cancel_of_the_old_one() {
    let mut turn = Turn::default();
    turn.cancel();

    turn.start();

    assert!(!turn.cancelling());
    assert_eq!(turn.stop(), TurnEnd::EndTurn);
}

#[test]
fn tools_that_started_and_did_not_end_are_listed_in_order() {
    let mut turn = Turn::default();
    turn.tool_started("toolu_1");
    turn.tool_started("toolu_2");
    turn.tool_started("toolu_3");
    turn.tool_finished("toolu_2");

    assert_eq!(turn.unfinished_tools(), ["toolu_1", "toolu_3"]);

    // The same call arrives again through another channel, and an unknown one ends.
    turn.tool_started("toolu_1");
    turn.tool_finished("toolu_9");
    assert_eq!(turn.unfinished_tools(), ["toolu_1", "toolu_3"]);

    turn.tool_finished("toolu_1");
    turn.tool_finished("toolu_1");
    assert_eq!(turn.unfinished_tools(), ["toolu_3"]);
}

#[test]
fn a_tool_that_finished_does_not_open_again_from_a_late_line() {
    let mut turn = Turn::default();
    turn.tool_started("toolu_1");
    turn.tool_finished("toolu_1");

    // The transcript may lag behind the hooks: its `tool_use` line comes after the result.
    turn.tool_started("toolu_1");

    assert!(turn.unfinished_tools().is_empty());
}

#[test]
fn a_new_prompt_starts_with_no_open_tools() {
    let mut turn = Turn::default();
    turn.tool_started("toolu_1");
    turn.tool_started("toolu_2");
    turn.tool_finished("toolu_2");

    turn.start();

    assert!(turn.unfinished_tools().is_empty());
    // The calls of the old turn are forgotten, so a new call may use their identifiers again.
    turn.tool_started("toolu_2");
    assert_eq!(turn.unfinished_tools(), ["toolu_2"]);
}
