//! Codex wants to connect to a computer. It only asks so if a company has limited its network, so
//! these requests follow its types and its source, and not a recording.

use evomix_protocol::{Action, Grant, Request};
use serde_json::{Value, json};

use super::{
    COMMAND, approval, ask, asked, begin_command, decisions, detail, is_refused, only_approval,
    request, with,
};
use crate::TestResult;
use crate::thread::ready;

fn connection(context: Value) -> Value {
    json!({"kind": "command", "itemId": "network#local#https#example.com#443#1",
        "environmentId": "local", "networkApprovalContext": context,
        "reason": "Network access to example.com requires approval",
        "command": null, "cwd": null, "commandActions": null,
        "proposedNetworkPolicyAmendments": [{"host": "example.com", "action": "allow"}],
        "availableDecisions": ["accept", "acceptForSession", "cancel"]})
}

fn to_example() -> Value {
    connection(json!({"host": "example.com", "protocol": "https"}))
}

fn connects() -> Action {
    Action::Connect {
        host: "example.com".to_owned(),
        protocol: "https".to_owned(),
    }
}

/// Codex does not say which command needs it.
#[test]
fn a_connection_is_asked_for_without_a_call() -> TestResult {
    let mut talk = ready()?;
    begin_command(&mut talk);
    talk.take_events();

    ask(&mut talk, 0, COMMAND, to_example());

    let expected = Request {
        reason: Some("Network access to example.com requires approval".to_owned()),
        ..request(approval(connects(), vec![Grant::SameAddress]))
    };
    assert_eq!(talk.take_events(), [asked(0, expected)]);
    Ok(())
}

#[test]
fn every_answer_to_a_connection_has_its_line() -> TestResult {
    decisions(|talk| ask(talk, 0, COMMAND, to_example()))
}

#[test]
fn a_connection_that_a_company_wants_to_decide_on_has_no_grant() -> TestResult {
    let mut talk = ready()?;
    let params = with(to_example(), "kind", json!("humanCommand"));
    ask(&mut talk, 0, COMMAND, params);
    let expected = approval(connects(), Vec::new());
    assert_eq!(only_approval(&mut talk)?, expected);
    Ok(())
}

#[test]
fn what_else_belongs_to_a_connection_is_a_detail() -> TestResult {
    let mut talk = ready()?;
    let context = json!({"host": "example.com", "protocol": "https", "port": 8443});
    let params = with(connection(context), "command", json!("curl example.com"));
    ask(&mut talk, 0, COMMAND, params);
    let expected = [
        detail("port", "8443"),
        detail("command", "curl example.com"),
    ];
    assert_eq!(only_approval(&mut talk)?.details, expected);
    Ok(())
}

#[test]
fn a_connection_to_nobody_is_refused() -> TestResult {
    for (context, missing) in [
        (json!({"protocol": "https"}), "host"),
        (json!({"host": "example.com"}), "protocol"),
    ] {
        let mut talk = ready()?;
        ask(&mut talk, 0, COMMAND, connection(context));
        let reason = format!(
            "Codex asked without saying what it wants to do.\nEvoMix refused it.\n\
             The request has no `{missing}`."
        );
        is_refused(&mut talk, &reason)?;
    }
    Ok(())
}
