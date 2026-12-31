//! Which tool call a permission request belongs to, and in which order the client sees both.

use std::time::Duration;

use agent_client_protocol::v1::schema::SessionUpdate;
use evomix_host::acp::HookReceiverConfig;
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::HttpReply;
use crate::mock::{MockPermissionChannel, ReceivedPermission, eventually};
use crate::mock_session::lock;
use crate::permission_hook::{PostedHook, decision_of};
use crate::receiver_setup::{AMPLE_QUEUE, LONG_EXPIRY, ReceiverSetup, receiver_config};

fn tool_call_id(received: &ReceivedPermission) -> &str {
    received.request.tool_call.tool_call_id.0.as_ref()
}

async fn announce_bash(setup: &ReceiverSetup, input: &Value, tool_use_id: &str) -> TestResult {
    let body = json!({"session_id": "s-live-hook", "tool_name": "Bash", "tool_input": input, "tool_use_id": tool_use_id});
    setup.post("PreToolUse", &body).await?;
    Ok(())
}

fn assert_plain_bash_request(received: &ReceivedPermission, tool_use_id: &str) {
    assert_eq!(tool_call_id(received), tool_use_id);
    let request = &received.request;
    assert_eq!(request.session_id.0.as_ref(), "acp-live");
    let options = request.options.iter();
    assert_eq!(
        options
            .map(|option| option.option_id.0.as_ref())
            .collect::<Vec<_>>(),
        vec![
            "allow-once",
            "reject-once",
            "reject-with-reason",
            "reject-and-stop"
        ]
    );
}

fn assert_exact_allow_reply(reply: &HttpReply, input: &Value) -> TestResult {
    let decision = json!({"behavior": "allow", "updatedInput": input});
    assert_eq!(decision_of(reply)?, decision);
    assert_eq!(
        reply.json()?,
        json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": decision
            }
        })
    );
    Ok(())
}

async fn assert_completion_closes_tool(setup: &ReceiverSetup, tool_use_id: &str) {
    let output = Some(json!({"stdout": "total 8"}));
    assert!(
        setup
            .tools
            .complete_tool(tool_use_id, false, "total 8", output)
            .await
    );
    assert_eq!(
        setup.mock.order_summary().last(),
        Some(&format!("tool_update:{tool_use_id}:completed"))
    );
}

#[tokio::test]
async fn allow_once_satisfies_strict_tool_ordering_and_hook_nesting() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let input = json!({"command": "ls -la", "description": "List files"});
    let pre = json!({
        "session_id": "s-live-hook", "tool_name": "Bash", "tool_input": input,
        "tool_use_id": "toolu_1", "hook_event_name": "PreToolUse",
    });
    let pre_reply = setup.post("PreToolUse", &pre).await?;
    assert_eq!(pre_reply.status, 200);
    assert_eq!(pre_reply.json()?, json!({}));

    let hook = setup.post_bash_permission(input.clone());
    let received = setup.mock.next_permission().await?;
    assert_plain_bash_request(&received, "toolu_1");
    setup.select_option(&received, "allow-once");
    assert_exact_allow_reply(&hook.reply().await?, &input)?;
    assert_eq!(
        setup.mock.order_summary(),
        vec![
            "tool_call:toolu_1:pending",
            "request_permission:toolu_1",
            "tool_update:toolu_1:in_progress",
        ]
    );
    assert!(
        setup.mock.cancelled_ids().is_empty(),
        "no cancel_request on normal answer"
    );

    assert_completion_closes_tool(&setup, "toolu_1").await;
    assert_eq!(setup.receiver.pending_permission_count(), 0);
    setup.receiver.close();
    Ok(())
}

async fn behavior_of(hook: PostedHook) -> TestResult<String> {
    let decision = hook.decision().await?;
    Ok(decision["behavior"].as_str().unwrap_or_default().to_owned())
}

#[tokio::test]
async fn concurrent_identical_inputs_pair_without_duplicates_or_cross_answers() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let input = json!({"command": "echo same", "nested": {"a": 1}});
    for tool_use_id in ["toolu_a", "toolu_b"] {
        announce_bash(&setup, &input, tool_use_id).await?;
    }

    let hooks = [input.clone(), input].map(|input| setup.post_bash_permission(input));
    let first = setup.mock.next_permission().await?;
    let second = setup.mock.next_permission().await?;
    let mut tool_ids = vec![tool_call_id(&first), tool_call_id(&second)];
    tool_ids.sort_unstable();
    assert_eq!(tool_ids, vec!["toolu_a", "toolu_b"]);

    let rejected = tool_call_id(&first).to_owned();
    let allowed = tool_call_id(&second).to_owned();
    setup.select_option(&first, "reject-once");
    setup.select_option(&second, "allow-once");
    let mut behaviors = Vec::new();
    for hook in hooks {
        behaviors.push(behavior_of(hook).await?);
    }
    behaviors.sort_unstable();
    assert_eq!(behaviors, vec!["allow", "deny"]);
    // The hooks have identical bodies, so each decision is checked through the tool it was asked about.
    let order = setup.mock.order_summary();
    assert!(
        order.contains(&format!("tool_update:{rejected}:failed")),
        "rejected tool ends failed: {order:?}"
    );
    assert!(
        order.contains(&format!("tool_update:{allowed}:in_progress")),
        "allowed tool runs: {order:?}"
    );

    let tool_calls = lock(&setup.mock.updates)
        .iter()
        .filter(|update| matches!(update, SessionUpdate::ToolCall(_)))
        .count();
    assert_eq!(tool_calls, 2, "only one tool_call per PreToolUse id");
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn a_call_that_another_hook_has_changed_stays_one_call() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    announce_bash(&setup, &json!({"command": "git status"}), "toolu_changed").await?;

    // Claude Code asks with the changed input and names no `tool_use_id`.
    let changed = json!({"command": "wrapped git status"});
    let hook = setup.post_bash_permission(changed.clone());
    let received = setup.mock.next_permission().await?;
    assert_eq!(tool_call_id(&received), "toolu_changed");
    let fields = &received.request.tool_call.fields;
    assert_eq!(
        fields.raw_input.as_ref(),
        Some(&changed),
        "the person sees what will run"
    );
    setup.select_option(&received, "allow-once");
    assert_exact_allow_reply(&hook.reply().await?, &changed)?;

    post_bash_completed(&setup, &changed, "toolu_changed").await?;
    assert_eq!(
        setup.mock.order_summary(),
        vec![
            "tool_call:toolu_changed:pending",
            "request_permission:toolu_changed",
            "tool_update:toolu_changed:in_progress",
            "tool_update:toolu_changed:completed",
        ]
    );
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn allow_after_tool_call_ended_leaves_the_hook_without_a_decision() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let input = json!({"command": "ls"});
    announce_bash(&setup, &input, "toolu_ended").await?;
    let hook = setup.post_bash_permission(input.clone());
    let received = setup.mock.next_permission().await?;
    assert_eq!(tool_call_id(&received), "toolu_ended");

    // The tool ends while its permission is still open, so the question is withdrawn and the hook has no decision.
    let failed = json!({
        "session_id": "acp-live", "tool_name": "Bash", "tool_input": input,
        "tool_use_id": "toolu_ended", "error": "interrupted",
    });
    assert_eq!(setup.post("PostToolUseFailure", &failed).await?.status, 200);
    eventually(|| {
        setup
            .tools_updated_to("failed")
            .iter()
            .any(|id| id == "toolu_ended")
    })
    .await?;

    assert_eq!(hook.reply().await?.json()?, json!({}));
    let cancels = setup.mock.cancelled_ids();
    assert_eq!(cancels.iter().filter(|id| **id == received.id).count(), 1);
    // A late answer changes nothing, and the call does not start.
    setup.select_option(&received, "allow-once");
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn late_pre_tool_and_jsonl_registration_pair_without_synthetic_ids() -> TestResult {
    // A wait far above scheduling jitter keeps a late PreToolUse from falling back to a synthetic id.
    let config = HookReceiverConfig {
        pairing_wait: Duration::from_secs(2),
        ..receiver_config("acp-live", LONG_EXPIRY)
    };
    let setup =
        ReceiverSetup::start_with(MockPermissionChannel::new(false), config, AMPLE_QUEUE).await?;

    // PreToolUse may arrive after the permission request, but within the wait that it allows.
    let input = json!({"command": "cargo test"});
    let hook = setup.post_bash_permission(input.clone());
    tokio::time::sleep(Duration::from_millis(10)).await;
    announce_bash(&setup, &input, "toolu_late").await?;
    let received = setup.mock.next_permission().await?;
    assert_eq!(tool_call_id(&received), "toolu_late");
    setup.select_option(&received, "allow-once");
    hook.reply().await?;

    // The transcript can supply the tool id as well.
    let input = json!({"command": "ls"});
    setup
        .tools
        .register_tool_use_id("s-live-hook", "Bash", &input, "toolu_jsonl");
    let hook = setup.post_bash_permission(input);
    let received = setup.mock.next_permission().await?;
    assert_eq!(tool_call_id(&received), "toolu_jsonl");
    setup.select_option(&received, "reject-once");
    assert_eq!(behavior_of(hook).await?, "deny");
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn synthetic_fallback_binds_later_jsonl_tool_without_second_tool_call() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let input = json!({"command": "make build"});
    let hook = setup.post_bash_permission(input.clone());
    let received = setup.mock.next_permission().await?;
    let synthetic = tool_call_id(&received);
    assert!(
        synthetic.starts_with("call_"),
        "fallback id is call_<hex>, got {synthetic}"
    );

    let tools = &setup.tools;
    let bound = tools.bind_tool_use("toolu_real_jsonl", "Bash", &input, None);
    assert_eq!(
        bound.await.0.as_ref(),
        synthetic,
        "JSONL tool_use binds to synthetic id"
    );
    let looked_up = tools.lookup_tool_id("toolu_real_jsonl");
    assert_eq!(looked_up.as_ref().map(|id| id.0.as_ref()), Some(synthetic));

    setup.select_option(&received, "allow-once");
    assert_eq!(behavior_of(hook).await?, "allow");

    // The transcript completes the tool by its real id, which must close the synthetic call.
    let completed = tools.complete_tool("toolu_real_jsonl", false, "built", None);
    assert!(completed.await);
    assert_eq!(
        setup.mock.order_summary(),
        vec![
            format!("tool_call:{synthetic}:pending"),
            format!("request_permission:{synthetic}"),
            format!("tool_update:{synthetic}:in_progress"),
            format!("tool_update:{synthetic}:completed"),
        ]
    );
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn post_tool_use_polymorphic_response_and_tool_use_id_completion() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let responses = [
        ("toolu_obj", json!({"stdout": "hello"})),
        ("toolu_arr", json!([{"type": "text", "text": "mcp ok"}])),
        ("toolu_str", json!("plain string result")),
        ("toolu_null", Value::Null),
    ];
    for (tool_use_id, tool_response) in &responses {
        let pre = json!({"session_id": "acp-live", "tool_name": "Bash", "tool_input": {"command": "x"}, "tool_use_id": tool_use_id});
        assert_eq!(setup.post("PreToolUse", &pre).await?.status, 200);
        let post = json!({"session_id": "acp-live", "tool_name": "Bash", "tool_input": {"command": "x"}, "tool_use_id": tool_use_id, "tool_response": tool_response, "duration_ms": 7});
        let reply = setup.post("PostToolUse", &post).await?;
        assert_eq!(reply.status, 200);
        assert_eq!(reply.json()?, json!({}));
    }
    eventually(|| {
        let completed = setup.tools_updated_to("completed");
        responses
            .iter()
            .all(|(tool_use_id, _)| completed.iter().any(|id| id == tool_use_id))
    })
    .await?;
    setup.receiver.close();
    Ok(())
}

/// Ends a Bash call through its `PostToolUse` hook and waits until the client sees it completed.
async fn post_bash_completed(
    setup: &ReceiverSetup,
    input: &Value,
    tool_use_id: &str,
) -> TestResult {
    let post = json!({
        "session_id": "s-live-hook", "tool_name": "Bash", "tool_input": input,
        "tool_use_id": tool_use_id, "tool_response": {"stdout": "done"},
    });
    assert_eq!(setup.post("PostToolUse", &post).await?.status, 200);
    eventually(|| {
        setup
            .tools_updated_to("completed")
            .iter()
            .any(|id| id == tool_use_id)
    })
    .await
}

#[tokio::test]
async fn ended_auto_allowed_call_does_not_pair_with_a_later_identical_call() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let input = json!({"command": "ls"});
    announce_bash(&setup, &input, "toolu_auto").await?;
    post_bash_completed(&setup, &input, "toolu_auto").await?;

    announce_bash(&setup, &input, "toolu_prompt").await?;
    let hook = setup.post_bash_permission(input);
    let received = setup.mock.next_permission().await?;
    assert_eq!(
        tool_call_id(&received),
        "toolu_prompt",
        "a call that already ended must not take the id of a later call"
    );
    setup.select_option(&received, "allow-once");
    assert_eq!(behavior_of(hook).await?, "allow");
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn ended_call_from_a_swept_turn_does_not_capture_a_later_permission() -> TestResult {
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let input = json!({"command": "pwd"});
    announce_bash(&setup, &input, "toolu_old").await?;
    post_bash_completed(&setup, &input, "toolu_old").await?;
    setup.tools.sweep_open("Turn ended").await;

    let hook = setup.post_bash_permission(input.clone());
    let received = setup.mock.next_permission().await?;
    assert!(
        tool_call_id(&received).starts_with("call_"),
        "a call from a finished turn must not answer a new permission, got {}",
        tool_call_id(&received)
    );
    setup.select_option(&received, "allow-once");
    assert_exact_allow_reply(&hook.reply().await?, &input)?;
    setup.receiver.close();
    Ok(())
}
