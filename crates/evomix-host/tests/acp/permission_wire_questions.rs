//! `AskUserQuestion` and `ExitPlanMode`, whose permission requests carry more than a yes or no.

use std::time::Duration;

use evomix_host::acp::permissions::MULTI_QUESTION_GUIDANCE;
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock_driver::MockDriver;
use crate::permission_hook::{PostedHook, decision_of, denied};
use crate::wire_frames::offered_option_ids;
use crate::wire_harness::WireClient;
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

async fn session_with_form_capability() -> TestResult<WireSession> {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client
        .initialize_with(json!(1), json!({"elicitation": {"form": {}}}))
        .await?;
    WireSession::open_first(client, &driver).await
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

#[tokio::test]
async fn multi_question_ask_user_uses_guidance_or_elicitation_form_capability() -> TestResult {
    let plain = WireSession::start(MockDriver::new()).await?;
    let two_questions = json!({
        "questions": [
            {"question": "Pick color?", "header": "Color", "options": [{"label": "Red", "description": "r"}, {"label": "Blue", "description": "b"}], "multiSelect": false},
            {"question": "Pick size?", "header": "Size", "options": [{"label": "S", "description": "s"}, {"label": "L", "description": "l"}], "multiSelect": false}
        ]
    });
    assert_answered_with_guidance(&plain, two_questions, json!([])).await?;
    plain.client.shutdown_and_join().await??;

    // Even a client that can show forms gets no question with several answers in the first milestone.
    let with_forms = session_with_form_capability().await?;
    for questions in [
        json!({"questions": [
            {"question": "Pick color?", "header": "Color", "options": [{"label": "Red"}]},
            {"question": "Pick size?", "header": "Size", "options": [{"label": "L"}]}
        ]}),
        json!({"questions": [{"question": "Multi?", "header": "M", "options": [{"label": "Red"}], "multiSelect": true}]}),
    ] {
        assert_answered_with_guidance(&with_forms, questions, Value::Null).await?;
    }
    assert!(
        with_forms
            .client
            .agent_requests("elicitation/create")
            .is_empty(),
        "no elicitation/create in M1 even with form capability"
    );

    assert_empty_plan_is_allowed_unchanged(&with_forms).await?;
    assert_array_tool_response_is_accepted(&with_forms).await?;
    with_forms.client.shutdown_and_join().await??;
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
