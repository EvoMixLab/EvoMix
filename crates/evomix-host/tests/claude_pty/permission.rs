//! The answers that the `PermissionRequest` hook takes.

use serde_json::{Value, json};

use crate::claude_pty::permission::{Answer, Request, Reply, reply_body};

fn request(extra: Value) -> Request {
    let mut body = json!({
        "session_id": "s1",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": {"command": "npm test", "description": "Run tests"},
    });
    if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            body.insert(key.clone(), value.clone());
        }
    }
    match serde_json::from_value(body) {
        Ok(request) => request,
        Err(error) => panic!("request: {error}"),
    }
}

fn suggestion(destination: &str) -> Value {
    json!({
        "type": "addRules",
        "rules": [{"toolName": "Bash", "ruleContent": "npm test"}],
        "behavior": "allow",
        "destination": destination,
    })
}

fn decision(reply: &Reply) -> Value {
    let body = reply_body(&request(json!({"permission_suggestions": [suggestion("localSettings")]})), reply);
    assert_eq!(body["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
    body["hookSpecificOutput"]["decision"].clone()
}

fn selected(option: &str) -> Reply {
    Reply::Selected {
        option: option.to_owned(),
        reason: None,
    }
}

#[test]
fn a_request_keeps_its_tool_and_input() {
    let request = request(json!({}));

    assert_eq!(request.tool_name, "Bash");
    assert_eq!(request.tool_input["command"], "npm test");
}

#[test]
fn an_allow_once_answer_returns_the_input_unchanged() {
    let body = reply_body(&request(json!({})), &selected("allow-once"));

    assert_eq!(body["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
    let decision = &body["hookSpecificOutput"]["decision"];
    assert_eq!(
        decision,
        &json!({
            "behavior": "allow",
            "updatedInput": {"command": "npm test", "description": "Run tests"},
        })
    );
}

#[test]
fn allowing_for_the_session_adds_the_proposed_rule_for_the_session_only() {
    let request = request(json!({"permission_suggestions": [
        suggestion("localSettings"),
        json!({"type": "addDirectories", "directories": ["/tmp"], "behavior": "allow",
            "destination": "localSettings"}),
    ]}));

    let body = reply_body(&request, &selected("allow-session"));

    let expected = json!([{
        "type": "addRules",
        "rules": [{"toolName": "Bash", "ruleContent": "npm test"}],
        "behavior": "allow",
        "destination": "session",
    }]);
    assert_eq!(body["hookSpecificOutput"]["decision"]["updatedPermissions"], expected);
    assert_eq!(request.permission_suggestions[0]["destination"], "localSettings");
}

#[test]
fn allowing_for_the_session_without_a_proposed_rule_only_allows_once() {
    let request = request(json!({"permission_suggestions": [
        json!({"type": "addDirectories", "directories": ["/tmp"], "behavior": "allow",
            "destination": "localSettings"}),
        json!({"type": "addRules", "rules": [{"toolName": "Bash"}], "behavior": "deny",
            "destination": "localSettings"}),
    ]}));

    let body = reply_body(&request, &selected("allow-session"));

    let decision = &body["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], "allow");
    assert!(decision.get("updatedPermissions").is_none(), "{decision}");
}

#[test]
fn allowing_in_the_project_saves_the_rule_in_the_project() {
    let request = request(json!({"permission_suggestions": [suggestion("userSettings")]}));

    let body = reply_body(&request, &selected("allow-always-project"));

    let saved = &body["hookSpecificOutput"]["decision"]["updatedPermissions"];
    assert_eq!(saved[0]["destination"], "localSettings");
    assert_eq!(saved[0]["rules"], json!([{"toolName": "Bash", "ruleContent": "npm test"}]));
}

#[test]
fn only_a_proposed_allow_rule_offers_allow_for_the_session() {
    let plain = request(json!({}));
    let rejections = [Answer::RejectOnce, Answer::RejectWithReason, Answer::RejectAndStop];
    let mut expected = vec![Answer::AllowOnce];
    expected.extend(rejections);
    assert_eq!(plain.answers(false), expected);
    assert_eq!(plain.answers(true), expected);

    let refused = request(json!({"permission_suggestions": [
        json!({"type": "addRules", "rules": [], "behavior": "allow", "destination": "localSettings"}),
    ]}));
    assert_eq!(refused.answers(false), expected);

    let proposed = request(json!({"permission_suggestions": [suggestion("localSettings")]}));
    let mut expected = vec![Answer::AllowOnce, Answer::AllowSession];
    expected.extend(rejections);
    assert_eq!(proposed.answers(false), expected);
    let mut expected = vec![Answer::AllowOnce, Answer::AllowSession, Answer::AllowProject];
    expected.extend(rejections);
    assert_eq!(proposed.answers(true), expected);
}

#[test]
fn a_plain_rejection_tells_claude_that_the_person_declined() {
    let reply = Reply::Selected {
        option: "reject-once".to_owned(),
        reason: Some("not used here".to_owned()),
    };

    let decision = decision(&reply);

    assert_eq!(
        decision,
        json!({"behavior": "deny", "message": "The user declined this tool use.", "interrupt": false})
    );
}

#[test]
fn a_rejection_with_a_reason_passes_the_reason_to_claude() {
    let reason = "Use the non-destructive listing flag instead.";
    let reply = Reply::Selected {
        option: "reject-with-reason".to_owned(),
        reason: Some(reason.to_owned()),
    };
    assert_eq!(
        decision(&reply),
        json!({"behavior": "deny", "message": reason, "interrupt": false})
    );

    for missing in [None, Some(String::new()), Some("  \n".to_owned())] {
        let reply = Reply::Selected {
            option: "reject-with-reason".to_owned(),
            reason: missing,
        };
        let decision = decision(&reply);
        assert_eq!(decision["message"], "The user declined this tool use.");
        assert_eq!(decision["interrupt"], false);
    }
}

#[test]
fn rejecting_and_stopping_interrupts_the_turn() {
    let reply = Reply::Selected {
        option: "reject-and-stop".to_owned(),
        reason: Some("No deletions.".to_owned()),
    };
    assert_eq!(
        decision(&reply),
        json!({"behavior": "deny", "message": "No deletions.", "interrupt": true})
    );

    let decision = decision(&selected("reject-and-stop"));
    assert_eq!(decision["message"], "The user declined this tool use.");
    assert_eq!(decision["interrupt"], true);
}

#[test]
fn a_closed_dialog_is_refused_without_an_answer() {
    let plain = decision(&Reply::Cancelled { stop_turn: false });
    assert_eq!(
        plain,
        json!({"behavior": "deny", "message": "Cancelled by user", "interrupt": false})
    );

    let stopping = decision(&Reply::Cancelled { stop_turn: true });
    assert_eq!(
        stopping,
        json!({"behavior": "deny", "message": "Cancelled by user", "interrupt": true})
    );
}

#[test]
fn an_expired_request_is_refused_with_a_reason() {
    let decision = decision(&Reply::Expired);

    assert_eq!(decision["behavior"], "deny");
    assert_eq!(decision["interrupt"], false);
    let message = decision["message"].as_str().unwrap_or_default();
    assert!(message.contains("expired"), "{message}");
}

#[test]
fn an_unknown_option_is_never_an_approval() {
    for option in ["allow-everything", "allow", "", "ALLOW-ONCE"] {
        let decision = decision(&Reply::Selected {
            option: option.to_owned(),
            reason: None,
        });
        assert_eq!(
            decision,
            json!({"behavior": "deny", "message": "Invalid permission option", "interrupt": false}),
            "{option}"
        );
    }
}

#[test]
fn answers_round_trip_through_their_identifiers() {
    let pairs = [
        (Answer::AllowOnce, "allow-once"),
        (Answer::AllowSession, "allow-session"),
        (Answer::AllowProject, "allow-always-project"),
        (Answer::RejectOnce, "reject-once"),
        (Answer::RejectWithReason, "reject-with-reason"),
        (Answer::RejectAndStop, "reject-and-stop"),
    ];
    for (answer, id) in pairs {
        assert_eq!(answer.id(), id);
        assert_eq!(Answer::from_id(id), Some(answer));
    }
    assert_eq!(Answer::from_id("allow"), None);
}
