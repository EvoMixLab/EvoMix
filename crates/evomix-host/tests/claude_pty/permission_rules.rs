//! What a person can allow for good: the rules of Claude Code that a `PermissionRequest` proposes.

use serde_json::{Value, json};

use crate::claude_pty::permission::{Answer, INVALID, Reply, Request, reply_body};

fn request(suggestions: Value) -> Request {
    let body = json!({
        "session_id": "s1",
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": {"command": "npm test", "description": "Run tests"},
        "permission_suggestions": suggestions,
    });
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

fn selected(option: &str) -> Reply {
    Reply::Selected {
        option: option.to_owned(),
        reason: None,
    }
}

fn decision(request: &Request, reply: &Reply, project_rules: bool) -> Value {
    let body = reply_body(request, reply, project_rules);
    assert_eq!(
        body["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
    body["hookSpecificOutput"]["decision"].clone()
}

#[test]
fn allowing_for_the_session_adds_the_proposed_rule_for_the_session_only() {
    let request = request(json!([
        suggestion("localSettings"),
        json!({"type": "addDirectories", "directories": ["/tmp"], "behavior": "allow",
            "destination": "localSettings"}),
    ]));

    let body = reply_body(&request, &selected("allow-session"), true);

    let expected = json!([{
        "type": "addRules",
        "rules": [{"toolName": "Bash", "ruleContent": "npm test"}],
        "behavior": "allow",
        "destination": "session",
    }]);
    assert_eq!(
        body["hookSpecificOutput"]["decision"]["updatedPermissions"],
        expected
    );
    assert_eq!(
        request.permission_suggestions[0]["destination"],
        "localSettings"
    );
}

#[test]
fn allow_for_the_session_without_a_proposed_rule_is_refused() {
    let request = request(json!([
        json!({"type": "addDirectories", "directories": ["/tmp"], "behavior": "allow",
            "destination": "localSettings"}),
        json!({"type": "addRules", "rules": [{"toolName": "Bash"}], "behavior": "deny",
            "destination": "localSettings"}),
    ]));

    let decision = decision(&request, &selected("allow-session"), true);

    assert_eq!(
        decision,
        json!({"behavior": "deny", "message": INVALID, "interrupt": false})
    );
}

#[test]
fn allowing_in_the_project_saves_the_rule_in_the_project() {
    let request = request(json!([suggestion("userSettings")]));

    let decision = decision(&request, &selected("allow-always-project"), true);

    assert_eq!(
        decision["updatedPermissions"][0]["destination"],
        "localSettings"
    );
    assert_eq!(
        decision["updatedPermissions"][0]["rules"],
        json!([{"toolName": "Bash", "ruleContent": "npm test"}])
    );
}

#[test]
fn an_option_that_was_not_offered_is_never_taken() {
    let request = request(json!([suggestion("localSettings")]));

    // The person does not allow rules to be saved in the project.
    let decision = decision(&request, &selected("allow-always-project"), false);

    assert_eq!(
        decision,
        json!({"behavior": "deny", "message": INVALID, "interrupt": false})
    );
}

#[test]
fn every_proposed_allow_rule_is_kept() {
    let request = request(json!([
        suggestion("localSettings"),
        json!({"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "npm run build"}],
            "behavior": "allow", "destination": "localSettings"}),
    ]));

    let decision = decision(&request, &selected("allow-session"), true);

    let rules = decision["updatedPermissions"].clone();
    assert_eq!(rules.as_array().map(Vec::len), Some(2));
    assert_eq!(rules[1]["rules"][0]["ruleContent"], "npm run build");
    assert_eq!(rules[1]["destination"], "session");
}

#[test]
fn a_suggestion_that_is_not_add_rules_offers_no_session_allow() {
    let request = request(json!([
        json!({"type": "replaceRules", "rules": [{"toolName": "Bash"}], "behavior": "allow",
            "destination": "localSettings"}),
    ]));

    assert_eq!(
        request.answers(true),
        [
            Answer::AllowOnce,
            Answer::RejectOnce,
            Answer::RejectWithReason,
            Answer::RejectAndStop
        ]
    );
}

#[test]
fn only_a_proposed_allow_rule_offers_allow_for_the_session() {
    let plain = request(json!([]));
    let rejections = [
        Answer::RejectOnce,
        Answer::RejectWithReason,
        Answer::RejectAndStop,
    ];
    let mut expected = vec![Answer::AllowOnce];
    expected.extend(rejections);
    assert_eq!(plain.answers(false), expected);
    assert_eq!(plain.answers(true), expected);

    let refused = request(json!([
        json!({"type": "addRules", "rules": [], "behavior": "allow", "destination": "localSettings"}),
    ]));
    assert_eq!(refused.answers(false), expected);

    let proposed = request(json!([suggestion("localSettings")]));
    let mut expected = vec![Answer::AllowOnce, Answer::AllowSession];
    expected.extend(rejections);
    assert_eq!(proposed.answers(false), expected);
    let mut expected = vec![
        Answer::AllowOnce,
        Answer::AllowSession,
        Answer::AllowProject,
    ];
    expected.extend(rejections);
    assert_eq!(proposed.answers(true), expected);
}

#[test]
fn a_null_list_of_suggestions_is_an_empty_one() {
    // `AskUserQuestion` and some other tools send `permission_suggestions: null`.
    let null = request(Value::Null);

    assert!(null.permission_suggestions.is_empty());
    assert!(!null.answers(true).contains(&Answer::AllowSession));
    assert!(!null.answers(true).contains(&Answer::AllowProject));
}

#[test]
fn an_mcp_rule_without_rule_content_offers_the_session_allow() {
    let suggestion = json!({
        "type": "addRules",
        "rules": [{"toolName": "mcp__probe-echo__echo_probe"}],
        "behavior": "allow",
        "destination": "localSettings",
    });
    let request = request(json!([suggestion]));

    assert!(request.answers(false).contains(&Answer::AllowSession));
    let decision = decision(&request, &selected("allow-session"), true);

    // The rule is kept as it came, without a `ruleContent` that MCP rules do not have.
    assert_eq!(
        decision["updatedPermissions"],
        json!([{
            "type": "addRules",
            "rules": [{"toolName": "mcp__probe-echo__echo_probe"}],
            "behavior": "allow",
            "destination": "session",
        }])
    );
}

#[test]
fn every_allow_answer_returns_the_input_it_was_given() {
    // An allow without `updatedInput` leaves ExitPlanMode waiting for a key in Claude Code.
    let request = request(json!([suggestion("localSettings")]));
    for option in ["allow-once", "allow-session", "allow-always-project"] {
        let decision = decision(&request, &selected(option), true);
        assert_eq!(decision["behavior"], "allow", "{option}");
        assert_eq!(
            decision["updatedInput"], request.tool_input,
            "{option} did not return the input"
        );
    }
    let empty = Request {
        tool_name: "ExitPlanMode".to_owned(),
        tool_input: json!({}),
        permission_suggestions: Vec::new(),
    };
    let decision = decision(&empty, &selected("allow-once"), true);
    assert_eq!(decision["updatedInput"], json!({}));
}
