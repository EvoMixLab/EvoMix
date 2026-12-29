//! The answers that the `PermissionRequest` hook takes.

use serde_json::{Value, json};

use crate::claude_pty::permission::{
    Answer, INVALID, QUESTIONS_UNSUPPORTED, Refusal, Reply, Request, refusal, reply_body,
};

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

fn decision(reply: &Reply) -> Value {
    let body = reply_body(&request(json!({})), reply, true);
    assert_eq!(
        body["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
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
    // The request proposes a rule, so a rule added by mistake would show up in the decision.
    let request = request(json!({"permission_suggestions": [{
        "type": "addRules",
        "rules": [{"toolName": "Bash", "ruleContent": "npm test"}],
        "behavior": "allow",
        "destination": "localSettings",
    }]}));

    let body = reply_body(&request, &selected("allow-once"), true);

    assert_eq!(
        body["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
    assert_eq!(
        body["hookSpecificOutput"]["decision"],
        json!({
            "behavior": "allow",
            "updatedInput": {"command": "npm test", "description": "Run tests"},
        })
    );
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

#[test]
fn a_question_offers_only_refusals_for_now() {
    let question = request(json!({
        "tool_name": "AskUserQuestion",
        "tool_input": {"questions": [{"question": "Which one?", "options": ["a", "b"]}]},
    }));

    for project_rules in [false, true] {
        assert_eq!(
            question.answers(project_rules),
            [
                Answer::RejectOnce,
                Answer::RejectWithReason,
                Answer::RejectAndStop
            ]
        );
    }
    // An allow option or an answer choice would approve the call without an answer.
    for option in ["allow-once", "allow-session", "choice:0", "choice:1"] {
        let body = reply_body(&question, &selected(option), true);
        assert_eq!(
            body["hookSpecificOutput"]["decision"],
            json!({"behavior": "deny", "message": QUESTIONS_UNSUPPORTED, "interrupt": false}),
            "{option}"
        );
    }
    let rejected = reply_body(&question, &selected("reject-once"), true);
    assert_eq!(
        rejected["hookSpecificOutput"]["decision"]["message"],
        "The user declined this tool use."
    );
    let stopped = reply_body(&question, &selected("reject-and-stop"), true);
    assert_eq!(stopped["hookSpecificOutput"]["decision"]["interrupt"], true);
}

#[test]
fn a_refusal_is_the_message_that_claude_receives() {
    let request = request(json!({}));

    assert_eq!(refusal(&request, &selected("allow-once"), true), None);
    assert_eq!(
        refusal(&request, &selected("reject-with-reason"), true),
        Some(Refusal {
            message: "The user declined this tool use.".to_owned(),
            interrupt: false,
        })
    );
    assert_eq!(
        refusal(&request, &selected("reject-and-stop"), true),
        Some(Refusal {
            message: "The user declined this tool use.".to_owned(),
            interrupt: true,
        })
    );
    assert_eq!(
        refusal(&request, &selected("allow-always-project"), false).map(|refusal| refusal.message),
        Some(INVALID.to_owned())
    );
}
