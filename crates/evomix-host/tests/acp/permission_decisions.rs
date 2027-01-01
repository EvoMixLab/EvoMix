//! Which options a permission request offers, and the hook decision behind each of them.

use agent_client_protocol::v1::schema::PermissionOptionKind;
use evomix_host::acp::permissions::{
    ALLOW_ONCE, ALLOW_SESSION, DEFAULT_DENY_MESSAGE, REJECT_AND_STOP, REJECT_ONCE,
    REJECT_WITH_REASON, allow_session_updates, decision_for_option, decision_from_response,
    deny_decision, permission_hook_reply, permission_options,
};
use serde_json::{Value, json};

use crate::TestResult;
use crate::permission_context::{allow_rule, context_for, option_ids, selected_response};

/// Checks that of all `suggestions` only `allow_rule` is kept, and only until the session ends.
fn assert_only_allow_rule_is_kept(suggestions: &[Value]) {
    let updates = allow_session_updates(suggestions).unwrap_or_default();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].get("destination"), Some(&json!("session")));
    assert_eq!(updates[0].get("type"), Some(&json!("addRules")));
    assert_eq!(updates[0].get("rules"), Some(&allow_rule()["rules"]));
    assert!(
        !serde_json::to_string(&updates)
            .unwrap_or_default()
            .contains("localSettings")
    );
}

#[test]
fn options_have_only_valid_kinds_and_session_only_with_allow_addrules() {
    let input = json!({"command": "ls"});
    let plain = permission_options("Bash", &input, &[]);
    assert_eq!(
        option_ids(&plain),
        [ALLOW_ONCE, REJECT_ONCE, REJECT_WITH_REASON, REJECT_AND_STOP]
    );
    for option in &plain {
        assert!(matches!(
            option.kind,
            PermissionOptionKind::AllowOnce | PermissionOptionKind::RejectOnce
        ));
    }

    let suggestions = [
        json!({"type": "setMode", "mode": "acceptEdits", "destination": "session"}),
        json!({"type": "addRules", "behavior": "deny", "destination": "localSettings", "rules": [{"toolName": "Bash"}]}),
        allow_rule(),
    ];
    let with_session = permission_options("Bash", &input, &suggestions);
    assert_eq!(with_session[0].option_id.0.as_ref(), ALLOW_ONCE);
    assert_eq!(with_session[1].option_id.0.as_ref(), ALLOW_SESSION);
    assert_eq!(with_session[1].kind, PermissionOptionKind::AllowAlways);
    assert_only_allow_rule_is_kept(&suggestions);

    assert_eq!(allow_session_updates(&[]), None);
    let suggestions_without_rules = [
        json!({"type": "addDirectories", "directories": ["/tmp"], "destination": "session"}),
        json!({"type": "setMode", "mode": "acceptEdits", "destination": "session"}),
    ];
    let without_rules = permission_options("Bash", &input, &suggestions_without_rules);
    assert!(
        !option_ids(&without_rules).contains(&ALLOW_SESSION),
        "addDirectories/setMode must never produce allow-session"
    );
}

fn assert_hook_reply_has_documented_bytes() -> TestResult {
    let reply = permission_hook_reply(deny_decision("nope", true));
    let expected = json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": {"behavior": "deny", "message": "nope", "interrupt": true}
        }
    });
    assert_eq!(reply, expected);
    assert_eq!(
        serde_json::to_string(&reply)?,
        r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"nope","interrupt":true}}}"#
    );
    Ok(())
}

#[test]
fn all_five_decisions_map_to_exact_hook_json_and_reason_comes_only_from_outer_meta() -> TestResult {
    let context = context_for("Bash", json!({"command": "ls -la"}), vec![allow_rule()]);

    assert_eq!(
        decision_for_option(ALLOW_ONCE, None, &context),
        json!({"behavior": "allow"})
    );

    let session_decision = decision_for_option(ALLOW_SESSION, None, &context);
    assert_eq!(session_decision.get("behavior"), Some(&json!("allow")));
    let updates = session_decision
        .get("updatedPermissions")
        .and_then(Value::as_array)
        .ok_or("updatedPermissions expected")?;
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].get("destination"), Some(&json!("session")));
    for option in &context.options {
        let meta = option.meta.as_ref();
        let suggestion = meta.and_then(|meta| meta.get("evomix/suggestion"));
        let is_lasting = option.option_id.0.as_ref() == ALLOW_SESSION;
        let expected = session_decision.get("updatedPermissions");
        assert_eq!(
            suggestion,
            expected.filter(|_| is_lasting),
            "the client sees what Claude Code gets"
        );
    }

    let advice = "Use the non-destructive listing flag instead.";
    for (option_id, reason, message, interrupt) in [
        (REJECT_ONCE, None, DEFAULT_DENY_MESSAGE, false),
        (REJECT_WITH_REASON, Some(advice), advice, false),
        (REJECT_WITH_REASON, Some(""), DEFAULT_DENY_MESSAGE, false),
        (REJECT_AND_STOP, Some("stop now"), "stop now", true),
        (REJECT_AND_STOP, None, DEFAULT_DENY_MESSAGE, true),
    ] {
        assert_eq!(
            decision_for_option(option_id, reason, &context),
            json!({"behavior": "deny", "message": message, "interrupt": interrupt}),
            "{option_id} with reason {reason:?}"
        );
    }
    assert_hook_reply_has_documented_bytes()
}

#[test]
fn allow_session_matches_measured_golden_json_byte_for_byte() -> TestResult {
    let command = "python3 -c \"open('as_counter.txt','a').write('X')\"";
    let tool_input = json!({"command": command, "description": "allow session probe"});
    let rules = json!([{"toolName": "Bash", "ruleContent": command}]);
    let suggestion = json!({
        "type": "addRules",
        "rules": rules,
        "behavior": "allow",
        "destination": "localSettings"
    });
    let context = context_for("Bash", tool_input, vec![suggestion]);
    assert!(context.has_option(ALLOW_SESSION));

    let reply = permission_hook_reply(decision_for_option(ALLOW_SESSION, None, &context));
    let expected = json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": {
                "behavior": "allow",
                "updatedPermissions": [
                    {"type": "addRules", "rules": rules, "behavior": "allow", "destination": "session"}
                ]
            }
        }
    });
    assert_eq!(reply, expected);
    assert_eq!(
        serde_json::to_string(&reply)?,
        serde_json::to_string(&expected)?,
        "key casing and nesting identical on serialized JSON"
    );
    Ok(())
}

/// Claude Code takes a yes to a plan or a question only with an input. With the input of any other tool it
/// goes through its rules again, and can ask once more where nobody sees it.
#[test]
fn only_a_yes_to_a_plan_or_a_question_has_an_input() {
    let question = json!({
        "questions": [{"question": "Full question text?", "header": "Hdr", "options": [{"label": "One"}, {"label": "Two"}], "multiSelect": false}]
    });
    let command = json!({"command": "python3 -c \"print(1)\""});
    for (context, has_input) in [
        (context_for("Bash", command, vec![allow_rule()]), false),
        (
            context_for("mcp__a__b", json!({}), vec![allow_rule()]),
            false,
        ),
        (context_for("ExitPlanMode", json!({}), vec![]), true),
        (context_for("AskUserQuestion", question, vec![]), true),
    ] {
        for option_id in option_ids(&context.options) {
            if option_id.starts_with("reject") {
                continue;
            }
            let response = selected_response(option_id);
            for decision in [
                decision_for_option(option_id, None, &context),
                decision_from_response(&response, &context),
            ] {
                assert_eq!(decision["behavior"], json!("allow"), "{option_id}");
                let input = decision.get("updatedInput");
                assert_eq!(input.is_some(), has_input, "{option_id}: {decision}");
                assert!(
                    input.is_none_or(Value::is_object),
                    "{option_id}: {decision}"
                );
            }
        }
    }
}
