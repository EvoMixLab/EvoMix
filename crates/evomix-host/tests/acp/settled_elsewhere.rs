//! A question ends with its call: its hook gets an empty reply, the client gets one cancel, and a late answer starts nothing.

use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::permission_hook::{PostedHook, decision_of};
use crate::wire_frames::written_frames;
use crate::wire_session::WireSession;

/// Opens a question about a Bash command; returns its hook and the request that the client got.
async fn open_question(session: &WireSession) -> TestResult<(PostedHook, Value)> {
    let hook = session.post_permission("Bash", json!({"command": "ls"}), json!([]))?;
    let permission = session.client.next_permission_request().await?;
    Ok((hook, permission))
}

fn call_of(permission: &Value) -> Value {
    permission["params"]["toolCall"]["toolCallId"].clone()
}

async fn post_hook(session: &WireSession, event: &str, body: Value) -> TestResult<u16> {
    Ok(post_url(&session.record.hook_url(event)?, &body)
        .await?
        .status)
}

fn tool_hook_body(tool_use_id: &Value) -> Value {
    json!({"session_id": "s-perm-wire", "tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_use_id": tool_use_id})
}

/// The statuses that the client was told for one call, in order.
fn statuses_of(session: &WireSession, call: &Value) -> TestResult<Vec<String>> {
    Ok(written_frames(&session.client)?
        .iter()
        .filter(|frame| frame.pointer("/params/update/toolCallId") == Some(call))
        .filter_map(|frame| {
            let status = frame.pointer("/params/update/status")?;
            status.as_str().map(str::to_owned)
        })
        .collect())
}

/// The hook gets an empty reply, the client gets one cancel, and a late answer starts nothing.
async fn assert_withdrawn(
    session: &WireSession,
    hook: PostedHook,
    permission: &Value,
) -> TestResult {
    assert_eq!(hook.reply().await?.json()?, json!({}));
    session.select_option(permission, "allow-once").await?;
    // The round trip orders the checks after the late answer and anything it could still cause.
    session.prompt("after").await?;
    assert_eq!(session.client.cancels_of(&permission["id"]), 1);
    let statuses = statuses_of(session, &call_of(permission))?;
    assert!(
        !statuses.iter().any(|status| status == "in_progress"),
        "a late answer starts nothing: {statuses:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_completed_call_withdraws_its_question() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_question(&session).await?;
    let mut body = tool_hook_body(&call_of(&permission));
    body["tool_response"] = json!("ok");
    assert_eq!(post_hook(&session, "PostToolUse", body).await?, 200);
    assert_withdrawn(&session, hook, &permission).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_failed_call_withdraws_its_question() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_question(&session).await?;
    let mut body = tool_hook_body(&call_of(&permission));
    body["error"] = json!("boom");
    body["is_interrupt"] = json!(false);
    assert_eq!(post_hook(&session, "PostToolUseFailure", body).await?, 200);
    assert_withdrawn(&session, hook, &permission).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_denied_call_withdraws_its_question() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_question(&session).await?;
    let mut body = tool_hook_body(&call_of(&permission));
    body["reason"] = json!("auto mode refused it");
    assert_eq!(post_hook(&session, "PermissionDenied", body).await?, 200);
    assert_withdrawn(&session, hook, &permission).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_result_row_of_the_call_withdraws_its_question() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_question(&session).await?;
    let call = call_of(&permission);
    session
        .record
        .tools
        .complete_tool(call.as_str().unwrap_or_default(), false, "ok", None)
        .await;
    assert_withdrawn(&session, hook, &permission).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_turn_that_ends_without_a_hook_withdraws_its_question() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_question(&session).await?;
    session.record.tools.sweep_open("Not completed").await;
    assert_withdrawn(&session, hook, &permission).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_call_whose_hook_hangs_up_ends_as_it_really_ended() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let call = json!("toolu_1");
    let mut body = tool_hook_body(&call);
    assert_eq!(post_hook(&session, "PreToolUse", body.clone()).await?, 200);
    let (hook, permission) = open_question(&session).await?;
    assert_eq!(call_of(&permission), call);

    hook.hang_up();
    eventually(|| session.client.cancels_of(&permission["id"]) == 1).await?;
    body["tool_response"] = json!("ok");
    assert_eq!(post_hook(&session, "PostToolUse", body).await?, 200);
    session.prompt("after").await?;
    assert_eq!(statuses_of(&session, &call)?, ["pending", "completed"]);
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A subagent's question, whose call has no `tool_call` of its own.
async fn open_subagent_question(session: &WireSession) -> TestResult<(PostedHook, Value)> {
    let body = json!({
        "session_id": "s-perm-wire", "tool_name": "Bash", "tool_input": {"command": "ls"},
        "permission_suggestions": [], "agent_id": "agent-1", "agent_type": "explore"
    });
    let hook = PostedHook::post(session.record.hook_url("PermissionRequest")?, body);
    let permission = session.client.next_permission_request().await?;
    Ok((hook, permission))
}

#[tokio::test]
async fn a_subagent_question_is_withdrawn_when_its_call_ends() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_subagent_question(&session).await?;
    let mut body = tool_hook_body(&call_of(&permission));
    body["agent_id"] = json!("agent-1");
    body["tool_response"] = json!("ok");
    assert_eq!(post_hook(&session, "PostToolUse", body).await?, 200);
    assert_withdrawn(&session, hook, &permission).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_subagent_question_is_withdrawn_when_its_call_is_refused_or_fails() -> TestResult {
    for (event, field) in [
        ("PermissionDenied", "reason"),
        ("PostToolUseFailure", "error"),
    ] {
        let session = WireSession::start(MockDriver::new()).await?;
        let (hook, permission) = open_subagent_question(&session).await?;
        let mut body = tool_hook_body(&call_of(&permission));
        body["agent_id"] = json!("agent-1");
        body[field] = json!("no");
        assert_eq!(post_hook(&session, event, body).await?, 200, "{event}");
        assert_withdrawn(&session, hook, &permission).await?;
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn a_subagent_question_is_withdrawn_when_its_subagent_stops() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_subagent_question(&session).await?;
    let body = json!({"session_id": "s-perm-wire", "agent_id": "agent-1", "agent_type": "explore"});
    assert_eq!(post_hook(&session, "SubagentStop", body).await?, 200);
    assert_withdrawn(&session, hook, &permission).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_answer_and_the_end_of_the_call_together_count_once() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let (hook, permission) = open_question(&session).await?;
    let mut body = tool_hook_body(&call_of(&permission));
    body["tool_response"] = json!("ok");
    session.select_option(&permission, "allow-once").await?;
    assert_eq!(post_hook(&session, "PostToolUse", body).await?, 200);

    // Either the answer counts, and the call starts, or the end counts, and the hook gets an empty reply.
    let reply = hook.reply().await?;
    let body = reply.json()?;
    session.prompt("after").await?;
    let cancels = session.client.cancels_of(&permission["id"]);
    if body == json!({}) {
        assert_eq!(cancels, 1, "the withdrawn question is cancelled once");
    } else {
        assert_eq!(decision_of(&reply)?["behavior"], json!("allow"), "{body}");
        assert_eq!(cancels, 0, "an answer that counts needs no cancel");
    }
    session.client.shutdown_and_join().await??;
    Ok(())
}
