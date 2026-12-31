//! Hook bodies in the shapes that Claude Code was seen to post, with optional keys left out.

use agent_client_protocol::v1::schema::StopReason;
use evomix_host::acp::permissions::{ALLOW_SESSION, decision_for_option};
use evomix_host::acp::turn::{TurnEndSignal, map_turn_end};
use evomix_host::acp::{HookEvent, InterruptHook, PermissionRequestHook, PostToolUseFailureHook};
use serde_json::json;

use crate::TestResult;
use crate::permission_context::context_for;

fn assert_absent_suggestions_are_empty() -> TestResult {
    for body in [
        json!({"session_id": "s", "tool_name": "AskUserQuestion", "tool_input": {}, "permission_suggestions": null}),
        json!({"session_id": "s", "tool_name": "ExitPlanMode", "tool_input": {}}),
    ] {
        let hook: PermissionRequestHook = serde_json::from_value(body)?;
        assert!(hook.permission_suggestions.is_empty());
    }
    Ok(())
}

/// Checks a tool of an MCP server, whose suggested rules have no `ruleContent`.
fn assert_mcp_tool_can_be_allowed_for_session() -> TestResult {
    let hook: PermissionRequestHook = serde_json::from_value(json!({
        "session_id": "s",
        "tool_name": "mcp__probe-echo__echo_probe",
        "tool_input": {"text": "hello"},
        "mcp_server": {"name": "probe-echo", "source": "dynamic"},
        "permission_suggestions": [{
            "type": "addRules",
            "rules": [{"toolName": "mcp__probe-echo__echo_probe"}],
            "behavior": "allow",
            "destination": "localSettings"
        }]
    }))?;
    let server = hook.extra.get("mcp_server");
    assert_eq!(
        server.and_then(|server| server.get("name")),
        Some(&json!("probe-echo"))
    );

    let context = context_for(
        &hook.tool_name,
        hook.tool_input,
        hook.permission_suggestions,
    );
    assert!(context.has_option(ALLOW_SESSION));
    let decision = decision_for_option(ALLOW_SESSION, None, &context);
    assert_eq!(decision["behavior"], json!("allow"));
    assert_eq!(decision["updatedInput"], json!({"text": "hello"}));
    assert_eq!(
        decision["updatedPermissions"],
        json!([{
            "type": "addRules",
            "rules": [{"toolName": "mcp__probe-echo__echo_probe"}],
            "behavior": "allow",
            "destination": "session"
        }])
    );
    Ok(())
}

/// Checks the interrupt that follows a refused permission, which has no `via`.
fn assert_interrupt_without_via_ends_turn() -> TestResult {
    let interrupt: InterruptHook = serde_json::from_value(json!({
        "session_id": "s", "source": "system", "reason": "permission_denied"
    }))?;
    assert!(interrupt.via.is_none());
    let signal =
        TurnEndSignal::from_hook(&HookEvent::Interrupt(interrupt)).ok_or("interrupt signal")?;
    for (client_cancelled, stop_reason) in
        [(false, StopReason::Refusal), (true, StopReason::Cancelled)]
    {
        let outcome = map_turn_end(&signal, client_cancelled).ok();
        assert_eq!(
            outcome.map(|outcome| outcome.stop_reason),
            Some(stop_reason)
        );
    }
    Ok(())
}

fn assert_tool_failure_with_all_keys_is_read() -> TestResult {
    let failure: PostToolUseFailureHook = serde_json::from_value(json!({
        "context_window": 100, "cwd": "/tmp", "duration_ms": 14, "effort": "high",
        "error": "Exit code 7\nSTDERR_PROBE_BOOM_42", "hook_event_name": "PostToolUseFailure",
        "is_interrupt": false, "model": "m", "permission_mode": "default", "prompt_id": "p",
        "session_id": "s", "tool_input": {"command": "curl x"}, "tool_name": "Bash",
        "tool_use_id": "toolu_fail42", "transcript_path": "/tmp/t.jsonl"
    }))?;
    assert_eq!(failure.tool_use_id, "toolu_fail42");
    assert_eq!(failure.error, "Exit code 7\nSTDERR_PROBE_BOOM_42");
    assert_eq!(
        serde_json::to_value(&failure)?.get("is_interrupt"),
        Some(&json!(false))
    );
    Ok(())
}

#[test]
fn permission_suggestions_null_missing_mcp_and_interrupt_via_optional() -> TestResult {
    assert_absent_suggestions_are_empty()?;
    assert_mcp_tool_can_be_allowed_for_session()?;
    assert_interrupt_without_via_ends_turn()?;
    assert_tool_failure_with_all_keys_is_read()
}
