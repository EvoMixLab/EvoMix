//! Hook events from a subagent stay out of the session's own stream, while its permission requests still reach the client.

use std::time::Duration;

use evomix_host::acp::HookEvent;
use serde_json::json;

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
async fn subagent_permission_request_still_reaches_the_client() -> TestResult {
    let setup = ReceiverSetup::start("s-subagent-perm", LONG_EXPIRY).await?;
    let body = json!({
        "session_id": "s-subagent-perm", "hook_event_name": "PermissionRequest",
        "agent_id": "agent-1", "tool_name": "Bash", "tool_input": {"command": "ls"},
        "permission_suggestions": []
    });
    let hook = PostedHook::post(setup.receiver.hook_url("PermissionRequest"), body);
    eventually(|| !setup.mock.sent_permissions().is_empty()).await?;
    let permission = setup.mock.sent_permissions().remove(0);
    setup.select_option(&permission, "allow-once");
    assert_eq!(hook.decision().await?["behavior"], json!("allow"));
    Ok(())
}
