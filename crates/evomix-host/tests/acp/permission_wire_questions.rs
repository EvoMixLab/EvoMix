//! `AskUserQuestion` and `ExitPlanMode`, whose permission requests carry more than a yes or no.

use std::time::Duration;

use evomix_host::acp::permissions::MULTI_QUESTION_GUIDANCE;
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock_driver::MockDriver;
use crate::permission_hook::{PostedHook, decision_of, denied};
use crate::wire_frames::offered_option_ids;
use crate::wire_session::WireSession;

/// Checks that Claude Code gets guidance at once, and the client no request at all.
async fn assert_answered_with_guidance(
    session: &WireSession,
    questions: Value,
    suggestions: Value,
) -> TestResult {
    let hook = session.post_permission("AskUserQuestion", questions, suggestions)?;
    let reply = hook.reply_within(Duration::from_secs(1)).await?;
    assert_eq!(decision_of(&reply)?, denied(MULTI_QUESTION_GUIDANCE));
    assert!(
        session
            .client
            .next_permission_within(Duration::from_millis(100))
            .await?
            .is_none(),
        "no session/request_permission for unsupported AskUserQuestion"
    );
    Ok(())
}

/// Posts an `ExitPlanMode` hook with an empty input and without the key `permission_suggestions`.
async fn assert_empty_plan_is_allowed_unchanged(session: &WireSession) -> TestResult {
    let hook = PostedHook::post(
        session.record.hook_url("PermissionRequest")?,
        json!({"session_id": "s-edge-b", "tool_name": "ExitPlanMode", "tool_input": {}}),
    );
    let permission = session.client.next_permission_request().await?;
    assert_eq!(
        permission.pointer("/params/toolCall/rawInput"),
        Some(&json!({}))
    );
    session.select_option(&permission, "allow-once").await?;
    assert_eq!(
        hook.decision().await?,
        json!({"behavior": "allow", "updatedInput": {}})
    );
    Ok(())
}

async fn assert_array_tool_response_is_accepted(session: &WireSession) -> TestResult {
    let reply = post_url(
        &session.record.hook_url("PostToolUse")?,
        &json!({"session_id": session.id, "tool_name": "mcp__probe-echo__echo_probe", "tool_input": {"text": "x"}, "tool_use_id": "toolu_mcp_arr", "tool_response": [{"type": "text", "text": "pong"}]}),
    )
    .await?;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()?, json!({}));
    Ok(())
}

/// A permission request has room for one question with one answer.
#[tokio::test]
async fn more_questions_get_guidance_if_the_client_has_no_forms() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let red = json!([{"label": "Red", "description": "r"}]);
    for questions in [
        json!({"questions": [
            {"question": "Pick color?", "header": "Color", "options": red, "multiSelect": false},
            {"question": "Pick size?", "header": "Size", "options": [{"label": "S"}]}
        ]}),
        json!({"questions": [
            {"question": "Multi?", "header": "M", "options": red, "multiSelect": true}
        ]}),
    ] {
        for suggestions in [json!([]), Value::Null] {
            assert_answered_with_guidance(&session, questions.clone(), suggestions).await?;
        }
    }
    let forms = session.client.agent_requests("elicitation/create");
    assert!(forms.is_empty(), "{forms:?}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_empty_plan_and_a_list_as_a_result_are_taken_as_they_are() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    assert_empty_plan_is_allowed_unchanged(&session).await?;
    assert_array_tool_response_is_accepted(&session).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn exit_plan_mode_plan_text_is_sent_whole_on_permission_tool_call() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let huge_plan = format!("# Plan\n{}", "x".repeat(90 * 1024));
    let hook = PostedHook::post(
        session.record.hook_url("PermissionRequest")?,
        json!({"session_id": "s-plan", "tool_name": "ExitPlanMode", "tool_input": {"plan": huge_plan, "planFilePath": "/tmp/plan.md"}}),
    );
    let permission = session.client.next_permission_request().await?;
    assert_eq!(
        offered_option_ids(&permission)?,
        vec![
            "allow-once",
            "allow-edits",
            "reject-once",
            "reject-with-reason",
            "reject-and-stop"
        ],
        "ExitPlanMode has no allow-session"
    );
    let content = permission["params"]["toolCall"]["content"]
        .as_array()
        .ok_or("plan content array on toolCall")?;
    let text = content
        .iter()
        .find_map(|block| block.pointer("/content/text").and_then(Value::as_str))
        .ok_or("plan text block")?;
    assert!(
        text == huge_plan,
        "the plan reaches the client whole: got {} of {} bytes",
        text.len(),
        huge_plan.len()
    );
    session.select_option(&permission, "reject-once").await?;
    assert_eq!(hook.reply().await?.status, 200);
    session.client.shutdown_and_join().await??;
    Ok(())
}
