//! The questions of Claude, which a client that can show forms gets as one form.

use std::time::Duration;

use evomix_host::acp::permissions::{
    CANCELLED_MESSAGE, DEFAULT_DENY_MESSAGE, INVALID_OPTION_MESSAGE, INVALID_OUTCOME_MESSAGE,
};
use serde_json::{Value, json};

use crate::TestResult;
use crate::permission_hook::{PostedHook, denied};
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

const FORM: &str = "elicitation/create";
const NO_ANSWER: &str = "The person did not answer, and wants you to decide.";

fn questions() -> Value {
    json!({"questions": [
        {"question": "Which color?", "header": "Color", "multiSelect": false, "options": [
            {"label": "Red", "description": "Like a rose"},
            {"label": "Blue", "preview": "~~~"},
        ]},
        {"question": "Which parts?", "header": "Parts", "multiSelect": true, "options": [
            {"label": "Search"}, {"label": "Export"},
        ]},
    ]})
}

/// Claude asks, and the client gets the form that comes after the first `known` ones.
async fn ask(session: &WireSession, known: usize) -> TestResult<(PostedHook, Value)> {
    let hook = session.post_permission("AskUserQuestion", questions(), Value::Null)?;
    let form = session.client.agent_request(FORM, known).await?;
    Ok((hook, form))
}

#[tokio::test]
async fn several_questions_are_one_form() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let (hook, form) = ask(&session, 0).await?;
    let call = form["params"]["toolCallId"].clone();
    let updates = session.client.session_updates(&session.id);
    assert!(
        updates.iter().any(|update| update["toolCallId"] == call),
        "the client knows the call: {updates:?}"
    );
    let own = json!({"type": "string", "title": "Own answer"});
    let expected = json!({
        "sessionId": session.id,
        "toolCallId": call,
        "mode": "form",
        "message": "Claude Code asks you something",
        "requestedSchema": {"type": "object", "properties": {
            "question_1": {"type": "string", "title": "Color", "description": "Which color?",
                "oneOf": [
                    {"const": "Red", "title": "Red", "description": "Like a rose"},
                    {"const": "Blue", "title": "Blue", "_meta": {"evomix/preview": "~~~"}},
                ]},
            "question_1_other": own,
            "question_2": {"type": "array", "title": "Parts", "description": "Which parts?",
                "items": {"anyOf": [
                    {"const": "Search", "title": "Search"},
                    {"const": "Export", "title": "Export"},
                ]}},
            "question_2_other": own,
        }},
        "_meta": {"evomix/tool": "AskUserQuestion", "evomix/cwd": "/tmp/client"},
    });
    // As texts, because the order of the questions counts.
    assert_eq!(form["params"].to_string(), expected.to_string());

    let content = json!({"question_1": "Blue", "question_2": ["Search", "Export"]});
    let answer = json!({"action": "accept", "content": content});
    session.client.respond(form["id"].clone(), answer).await?;
    let mut input = questions();
    input["answers"] = json!({"Which color?": "Blue", "Which parts?": "Search, Export"});
    input["annotations"] = json!({"Which color?": {"preview": "~~~"}});
    let allowed = json!({"behavior": "allow", "updatedInput": input});
    assert_eq!(hook.decision().await?, allowed);
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A permission request has no place for what an option means, or for a person's own words.
#[tokio::test]
async fn one_question_is_a_form_too() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let input = json!({"questions": [{"question": "Which color?", "header": "Color",
        "options": [{"label": "Red", "description": "Like a rose"}]}]});
    let hook = session.post_permission("AskUserQuestion", input.clone(), Value::Null)?;
    let form = session.client.agent_request(FORM, 0).await?;
    let answer = json!({"action": "accept", "content": {"question_1_other": "Green"}});
    session.client.respond(form["id"].clone(), answer).await?;
    let mut input = input;
    input["answers"] = json!({"Which color?": "Green"});
    let allowed = json!({"behavior": "allow", "updatedInput": input});
    assert_eq!(hook.decision().await?, allowed);
    let another = session.client.next_permission_within(Duration::ZERO);
    assert_eq!(another.await?, None);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_form_without_an_answer_is_a_refusal() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let why = json!({"evomix/reason": "Not today"});
    let ends = |message: &str| json!({"behavior": "deny", "message": message, "interrupt": true});
    let cases = [
        (json!({"action": "decline"}), denied(NO_ANSWER)),
        (
            json!({"action": "decline", "_meta": why}),
            denied("Not today"),
        ),
        (json!({"action": "cancel"}), ends(DEFAULT_DENY_MESSAGE)),
        (json!({"action": "cancel", "_meta": why}), ends("Not today")),
        (json!({"action": "accept"}), denied(NO_ANSWER)),
        (
            json!({"action": "accept", "content": {"question_1": "Green"}}),
            denied(INVALID_OPTION_MESSAGE),
        ),
        (json!({"action": "later"}), denied(INVALID_OUTCOME_MESSAGE)),
        (json!(1), denied(INVALID_OUTCOME_MESSAGE)),
    ];
    let count = cases.len();
    for (known, (answer, decision)) in cases.into_iter().enumerate() {
        let (hook, form) = ask(&session, known).await?;
        session
            .client
            .respond(form["id"].clone(), answer.clone())
            .await?;
        assert_eq!(hook.decision().await?, decision, "{answer}");
    }
    let (hook, form) = ask(&session, count).await?;
    session
        .client
        .respond_error(form["id"].clone(), -32800, "cancelled")
        .await?;
    assert_eq!(hook.decision().await?, denied(CANCELLED_MESSAGE));
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// *Don't Answer* would stop only the subagent, and the turn would go on.
#[tokio::test]
async fn a_subagent_goes_on_without_an_answer() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let body = json!({"session_id": "s", "tool_name": "AskUserQuestion", "tool_input": questions(),
        "agent_id": "agent-1", "agent_type": "Explore"});
    let hook = PostedHook::post(session.record.hook_url("PermissionRequest")?, body);
    let form = session.client.agent_request(FORM, 0).await?;
    assert_eq!(
        form["params"]["_meta"]["evomix/subagent"],
        json!({"id": "agent-1", "type": "Explore"})
    );
    let answer = json!({"action": "cancel"});
    session.client.respond(form["id"].clone(), answer).await?;
    assert_eq!(hook.decision().await?, denied(NO_ANSWER));
    session.client.shutdown_and_join().await??;
    Ok(())
}
