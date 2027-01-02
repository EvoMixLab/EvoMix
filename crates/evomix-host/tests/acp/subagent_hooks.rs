//! Hook events from a subagent stay out of the session's own stream, while its permission requests still reach the client.

use std::time::Duration;

use evomix_host::acp::HookEvent;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_session::lock;
use crate::permission_hook::PostedHook;
use crate::receiver_setup::{LONG_EXPIRY, ReceiverSetup};

#[tokio::test]
async fn subagent_tool_events_stay_out_of_the_session_stream() -> TestResult {
    let mut setup = ReceiverSetup::start("s-subagent", LONG_EXPIRY).await?;
    let pre = json!({
        "session_id": "s-subagent", "hook_event_name": "PreToolUse", "agent_id": "agent-1",
        "tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_use_id": "toolu_sub"
    });
    let done = json!({
        "session_id": "s-subagent", "hook_event_name": "PostToolUse", "agent_id": "agent-1",
        "tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_use_id": "toolu_sub",
        "tool_response": {"stdout": "ok"}
    });
    let stop = json!({
        "session_id": "s-subagent", "hook_event_name": "Stop", "agent_id": "agent-1",
        "stop_hook_active": false
    });
    for body in [&pre, &done, &stop] {
        let event = body["hook_event_name"].as_str().ok_or("event name")?;
        let reply = setup.post(event, body).await?;
        assert_eq!(reply.status, 200, "a {event} from a subagent is accepted");
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        lock(&setup.mock.updates).is_empty(),
        "a subagent tool is never announced as a session tool"
    );
    assert!(
        setup.events.try_recv().is_err(),
        "no subagent event reaches the session stream"
    );

    // The same kind of event from the session itself still arrives, so the filter is by origin.
    let main_stop =
        json!({"session_id": "s-subagent", "hook_event_name": "Stop", "stop_hook_active": false});
    assert_eq!(setup.post("Stop", &main_stop).await?.status, 200);
    assert!(matches!(setup.events.try_recv(), Ok(HookEvent::Stop(_))));
    Ok(())
}

#[tokio::test]
async fn subagent_lifecycle_events_still_reach_the_session_stream() -> TestResult {
    let mut setup = ReceiverSetup::start("s-subagent-life", LONG_EXPIRY).await?;
    let start = json!({
        "session_id": "s-subagent-life", "hook_event_name": "SubagentStart",
        "agent_id": "agent-1", "agent_type": "Explore"
    });
    assert_eq!(setup.post("SubagentStart", &start).await?.status, 200);
    assert!(matches!(
        setup.events.try_recv(),
        Ok(HookEvent::SubagentStart(_))
    ));
    Ok(())
}

#[tokio::test]
async fn subagent_permission_request_names_the_subagents_own_call() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-perm", LONG_EXPIRY).await?;
    subagent_pre_tool(&setup, "s-subagent-perm", "agent-1", "toolu_sub", "ls").await?;
    let (request, decision) =
        answer_subagent_permission(&setup, "s-subagent-perm", "agent-1", "ls").await?;
    assert_eq!(
        request["toolCall"]["toolCallId"],
        json!("toolu_sub"),
        "the request carries the subagent's own tool_use_id: {request}"
    );
    assert!(
        request["toolCall"]["title"]
            .as_str()
            .is_some_and(|title| title.starts_with("Explore: ")),
        "the title begins with the subagent type: {request}"
    );
    assert_eq!(
        request["_meta"],
        json!({"evomix/tool": "Bash",
            "evomix/subagent": {"id": "agent-1", "type": "Explore"}}),
        "the request says which subagent asks, and for which tool: {request}"
    );
    assert_eq!(decision["behavior"], json!("allow"));
    assert!(
        lock(&setup.mock.updates).is_empty(),
        "a subagent's request announces no session tool call"
    );
    Ok(())
}

#[tokio::test]
async fn a_subagent_permission_offers_no_reject_and_stop() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-options", LONG_EXPIRY).await?;
    let (request, _) =
        answer_subagent_permission(&setup, "s-subagent-options", "agent-1", "ls").await?;
    let offered = request["options"].as_array().is_some_and(|options| {
        options
            .iter()
            .any(|option| option["optionId"] == json!("reject-and-stop"))
    });
    assert!(
        !offered,
        "reject-and-stop would stop only the subagent, so it is not offered: {request}"
    );
    Ok(())
}

#[tokio::test]
async fn a_subagent_permission_pairs_only_with_its_own_agent() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-agents", LONG_EXPIRY).await?;
    subagent_pre_tool(&setup, "s-subagent-agents", "agent-2", "toolu_two", "ls").await?;
    subagent_pre_tool(&setup, "s-subagent-agents", "agent-1", "toolu_one", "ls").await?;
    let (request, _) =
        answer_subagent_permission(&setup, "s-subagent-agents", "agent-1", "ls").await?;
    assert_eq!(
        request["toolCall"]["toolCallId"],
        json!("toolu_one"),
        "agent-1 gets its own call, not the earlier call of agent-2: {request}"
    );
    Ok(())
}

#[tokio::test]
async fn a_subagent_call_that_another_hook_has_changed_keeps_its_id() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-changed", LONG_EXPIRY).await?;
    subagent_pre_tool(&setup, "s-subagent-changed", "agent-2", "toolu_two", "ls").await?;
    subagent_pre_tool(&setup, "s-subagent-changed", "agent-1", "toolu_one", "ls").await?;
    let (request, _) =
        answer_subagent_permission(&setup, "s-subagent-changed", "agent-1", "wrapped ls").await?;
    assert_eq!(
        request["toolCall"]["toolCallId"],
        json!("toolu_one"),
        "{request}"
    );
    Ok(())
}

#[tokio::test]
async fn a_changed_subagent_call_that_could_be_two_gets_an_id_of_its_own() -> TestResult {
    let session_id = "s-subagent-unclear";
    let setup = ReceiverSetup::start(session_id, LONG_EXPIRY).await?;
    subagent_pre_tool(&setup, session_id, "agent-1", "toolu_make", "make").await?;
    subagent_pre_tool(&setup, session_id, "agent-1", "toolu_ls", "ls").await?;
    for (command, expected) in [("wrapped ls", None), ("make", Some("toolu_make"))] {
        let (request, _) =
            answer_subagent_permission(&setup, session_id, "agent-1", command).await?;
        let id = request["toolCall"]["toolCallId"].as_str().ok_or("no id")?;
        assert!(
            expected.map_or(id.starts_with("call_"), |expected| id == expected),
            "{command}: {request}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_finished_subagent_call_does_not_answer_a_later_permission() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-done", LONG_EXPIRY).await?;
    subagent_pre_tool(&setup, "s-subagent-done", "agent-1", "toolu_done", "ls").await?;
    let done = json!({
        "session_id": "s-subagent-done", "hook_event_name": "PostToolUse",
        "agent_id": "agent-1", "agent_type": "Explore", "tool_name": "Bash",
        "tool_input": {"command": "ls"}, "tool_use_id": "toolu_done",
        "tool_response": {"stdout": "ok"}
    });
    assert_eq!(setup.post("PostToolUse", &done).await?.status, 200);
    let (request, _) =
        answer_subagent_permission(&setup, "s-subagent-done", "agent-1", "ls").await?;
    assert!(
        request["toolCall"]["toolCallId"]
            .as_str()
            .is_some_and(|id| id.starts_with("call_")),
        "a call that has finished is not paired with a later request: {request}"
    );
    Ok(())
}

#[tokio::test]
async fn subagent_stop_forgets_the_calls_it_never_finished() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-stop", LONG_EXPIRY).await?;
    subagent_pre_tool(&setup, "s-subagent-stop", "agent-1", "toolu_left", "ls").await?;
    let stop = json!({
        "session_id": "s-subagent-stop", "hook_event_name": "SubagentStop",
        "agent_id": "agent-1", "agent_type": "Explore", "stop_hook_active": false
    });
    assert_eq!(setup.post("SubagentStop", &stop).await?.status, 200);
    let (request, _) =
        answer_subagent_permission(&setup, "s-subagent-stop", "agent-1", "ls").await?;
    assert!(
        request["toolCall"]["toolCallId"]
            .as_str()
            .is_some_and(|id| id.starts_with("call_")),
        "the stopped subagent's call is not paired any more: {request}"
    );
    Ok(())
}

#[tokio::test]
async fn a_subagent_permission_without_its_type_is_denied() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-untyped", LONG_EXPIRY).await?;
    let body = json!({
        "session_id": "s-subagent-untyped", "hook_event_name": "PermissionRequest",
        "agent_id": "agent-1", "tool_name": "Bash", "tool_input": {"command": "ls"},
        "permission_suggestions": []
    });
    let hook = PostedHook::post(setup.receiver.hook_url("PermissionRequest"), body);
    let decision = tokio::time::timeout(Duration::from_secs(5), hook.decision()).await??;
    assert_eq!(decision["behavior"], json!("deny"));
    assert!(
        setup.mock.sent_permissions().is_empty(),
        "no request reaches the client for a subagent without a type"
    );
    Ok(())
}

#[tokio::test]
async fn a_subagent_permission_does_not_pair_with_a_session_tool_call() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-pair", LONG_EXPIRY).await?;
    let pre = json!({
        "session_id": "s-subagent-pair", "hook_event_name": "PreToolUse",
        "tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_use_id": "toolu_main"
    });
    assert_eq!(setup.post("PreToolUse", &pre).await?.status, 200);
    eventually(|| !lock(&setup.mock.updates).is_empty()).await?;

    let body = json!({
        "session_id": "s-subagent-pair", "hook_event_name": "PermissionRequest",
        "agent_id": "agent-1", "agent_type": "Explore", "tool_name": "Bash",
        "tool_input": {"command": "ls"}, "permission_suggestions": []
    });
    let hook = PostedHook::post(setup.receiver.hook_url("PermissionRequest"), body);
    eventually(|| !setup.mock.sent_permissions().is_empty()).await?;
    let permission = setup.mock.sent_permissions().remove(0);
    let request = serde_json::to_value(&permission.request)?;
    assert_ne!(
        request["toolCall"]["toolCallId"],
        json!("toolu_main"),
        "the subagent's request does not take over the session's pending call"
    );
    setup.select_option(&permission, "allow-once");
    assert_eq!(hook.decision().await?["behavior"], json!("allow"));
    assert!(
        setup.tools_updated_to("in_progress").is_empty(),
        "the session's own call is not moved by the subagent's allow"
    );
    assert_eq!(
        lock(&setup.mock.updates).len(),
        1,
        "only the session's own tool call was announced"
    );
    Ok(())
}

/// Posts a subagent's `PreToolUse`, which is only recorded so that its later permission request pairs with it.
async fn subagent_pre_tool(
    setup: &ReceiverSetup,
    session: &str,
    agent: &str,
    tool_use_id: &str,
    command: &str,
) -> TestResult {
    let body = json!({
        "session_id": session, "hook_event_name": "PreToolUse", "agent_id": agent,
        "agent_type": "Explore", "tool_name": "Bash", "tool_input": {"command": command},
        "tool_use_id": tool_use_id
    });
    assert_eq!(setup.post("PreToolUse", &body).await?.status, 200);
    Ok(())
}

/// Posts a subagent's `Bash` permission request, allows it, and returns the request the client saw with the hook's decision.
async fn answer_subagent_permission(
    setup: &ReceiverSetup,
    session: &str,
    agent: &str,
    command: &str,
) -> TestResult<(Value, Value)> {
    let body = json!({
        "session_id": session, "hook_event_name": "PermissionRequest", "agent_id": agent,
        "agent_type": "Explore", "tool_name": "Bash", "tool_input": {"command": command},
        "permission_suggestions": []
    });
    let earlier = setup.mock.sent_permissions().len();
    let hook = PostedHook::post(setup.receiver.hook_url("PermissionRequest"), body);
    eventually(|| setup.mock.sent_permissions().len() > earlier).await?;
    let permission = setup.mock.sent_permissions().remove(earlier);
    let request = serde_json::to_value(&permission.request)?;
    setup.select_option(&permission, "allow-once");
    let decision = hook.decision().await?;
    Ok((request, decision))
}
