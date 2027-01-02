use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::v1::schema::SessionId;
use evomix_host::acp::tools::ToolHandle;
use evomix_host::acp::{HookReceiver, HookReceiverConfig, PermissionChannel};
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock::{MockPermissionChannel, selected};

const SESSION: &str = "acp-denied";
const TOOL_USE_ID: &str = "toolu_denied";
const OUR_REASON: &str = "Use ls instead";
/// Stand-in for the built-in text Claude Code writes into the transcript for a rejected tool use.
const CLI_TEMPLATE: &str = "The user doesn't want to proceed with this tool use. The tool use was rejected. STOP what you are doing and wait for the user to tell you how to proceed.";

/// Every `tool_call` and `tool_call_update` for `tool_use_id`, serialized the way the client receives them.
fn tool_updates_for(mock: &MockPermissionChannel, tool_use_id: &str) -> TestResult<Vec<Value>> {
    let updates = mock.updates.lock().map_err(|_| "update log poisoned")?;
    let mut matched = Vec::new();
    for update in updates.iter() {
        let value = serde_json::to_value(update)?;
        if value.get("toolCallId") == Some(&json!(tool_use_id)) {
            matched.push(value);
        }
    }
    Ok(matched)
}

fn failed_updates(updates: &[Value]) -> Vec<&Value> {
    updates
        .iter()
        .filter(|update| update.get("status") == Some(&json!("failed")))
        .collect()
}

/// Checks that exactly one update failed, and that it carries `OUR_REASON`.
fn assert_failed_with_our_reason(updates: &[Value]) {
    let failed = failed_updates(updates);
    assert_eq!(failed.len(), 1, "one failed update for the denied tool");
    assert_eq!(
        failed[0]["content"][0]["content"]["text"],
        json!(OUR_REASON)
    );
}

/// Posts PreToolUse and then the PermissionRequest for the Bash call, rejects it with `OUR_REASON`,
/// and checks the deny decision that the hook returns.
async fn deny_with_our_reason(
    mock: &Arc<MockPermissionChannel>,
    receiver: &HookReceiver,
) -> TestResult {
    let input = json!({"command": "rm -rf build"});
    let pre = json!({
        "session_id": SESSION, "tool_name": "Bash", "tool_input": input,
        "tool_use_id": TOOL_USE_ID, "hook_event_name": "PreToolUse",
    });
    let pre_reply = post_url(&receiver.hook_url("PreToolUse"), &pre).await?;
    assert_eq!(pre_reply.status, 200);

    let perm = json!({
        "session_id": SESSION, "transcript_path": "/tmp/transcript.jsonl", "cwd": "/tmp",
        "permission_mode": "default", "hook_event_name": "PermissionRequest",
        "tool_name": "Bash", "tool_input": input, "permission_suggestions": [],
    });
    let url = receiver.hook_url("PermissionRequest");
    let http_task = tokio::spawn(async move { post_url(&url, &perm).await });

    // The permission request pairs with the tool call that PreToolUse announced.
    let received = mock.next_permission().await?;
    assert_eq!(
        received.request.tool_call.tool_call_id.0.as_ref(),
        TOOL_USE_ID
    );
    mock.answer(
        &received.id,
        selected("reject-with-reason", Some(OUR_REASON)),
    );
    let reply = tokio::time::timeout(Duration::from_secs(2), http_task)
        .await
        .map_err(|_| "HTTP permission hook timed out")?
        .map_err(|err| format!("http task failed: {err}"))??;

    let decision = reply
        .json()?
        .pointer("/hookSpecificOutput/decision")
        .cloned()
        .ok_or("missing hookSpecificOutput.decision")?;
    assert_eq!(decision["behavior"], json!("deny"));
    assert_eq!(decision["message"], json!(OUR_REASON));
    Ok(())
}

#[tokio::test]
async fn denied_tool_keeps_our_reason_when_jsonl_template_arrives() -> TestResult {
    let mock = MockPermissionChannel::new();
    let tools = ToolHandle::new(
        SessionId::new(SESSION),
        mock.updates_sender(),
        Duration::from_millis(50),
    );
    let (hook_tx, _hook_events) = evomix_host::acp::hook_event_channel(1024);
    let receiver = HookReceiver::start(
        HookReceiverConfig {
            session_id: SessionId::new(SESSION),
            approval_expiry: Duration::from_secs(1800),
            pairing_wait: Duration::from_millis(50),
            ..Default::default()
        },
        mock.clone() as Arc<dyn PermissionChannel>,
        tools.clone(),
        hook_tx,
    )
    .await?;

    deny_with_our_reason(&mock, &receiver).await?;

    // The denied tool fails once, carrying the same reason the hook returned.
    tools.flush().await?;
    let before = tool_updates_for(&mock, TOOL_USE_ID)?;
    assert_failed_with_our_reason(&before);

    // The transcript's rejection template arrives later and must not replace our reason.
    let completed_by_jsonl = tools
        .complete_tool(TOOL_USE_ID, true, CLI_TEMPLATE, None)
        .await;
    tools.flush().await?;
    assert!(
        !completed_by_jsonl,
        "a JSONL tool_result must not complete a tool that is already failed"
    );
    let after = tool_updates_for(&mock, TOOL_USE_ID)?;
    assert_eq!(
        after.len(),
        before.len(),
        "no second tool_call_update after the JSONL template"
    );
    assert_failed_with_our_reason(&after);
    receiver.close();
    Ok(())
}
