use std::time::Duration;

use agent_client_protocol::v1::schema::{SessionId, SessionUpdate, ToolCallStatus, ToolKind};
use evomix_host::acp::UpdateSender;
use evomix_host::acp::tools::{ToolHandle, tool_kind_and_title, tool_response_text};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::TestResult;

fn make_tools() -> (ToolHandle, mpsc::Receiver<SessionUpdate>) {
    let (sender, receiver) = mpsc::channel(1024);
    let tools = ToolHandle::new(
        SessionId::new("acp-s1"),
        UpdateSender::from_channel(sender),
        Duration::from_millis(50),
    );
    (tools, receiver)
}

fn collect_updates(receiver: &mut mpsc::Receiver<SessionUpdate>) -> Vec<SessionUpdate> {
    let mut out = Vec::new();
    while let Ok(update) = receiver.try_recv() {
        out.push(update);
    }
    out
}

fn tool_status(update: &SessionUpdate) -> Option<ToolCallStatus> {
    match update {
        SessionUpdate::ToolCall(tool_call) => Some(tool_call.status),
        SessionUpdate::ToolCallUpdate(tool_update) => tool_update.fields.status,
        _ => None,
    }
}

#[test]
fn tool_kind_and_title_follow_spec_table() -> TestResult {
    let table = json!([
        ["Read", {"file_path": "/tmp/a.rs"}, "read", "/tmp/a.rs"],
        ["Read", {}, "read", "Read"],
        ["Write", {"file_path": "/tmp/x"}, "edit", "/tmp/x"],
        ["Edit", {"file_path": "/tmp/x"}, "edit", "/tmp/x"],
        ["NotebookEdit", {"file_path": "/tmp/x"}, "edit", "/tmp/x"],
        ["Bash", {"command": "ls -la\npwd", "description": "List files"}, "execute", "List files"],
        ["Bash", {"command": "ls -la\npwd"}, "execute", "ls -la"],
        ["Grep", {"pattern": "foo"}, "search", "foo"],
        ["WebSearch", {"query": "acp v1"}, "search", "acp v1"],
        ["WebFetch", {"url": "https://example.com"}, "fetch", "https://example.com"],
        ["ExitPlanMode", {}, "other", "ExitPlanMode"],
        ["Task", {"description": "Explore"}, "other", "Explore"],
        ["mcp__srv__do", {}, "other", "mcp__srv__do"]
    ]);
    let table: Vec<(String, Value, ToolKind, String)> = serde_json::from_value(table)?;
    for (tool_name, input, kind, title) in table {
        assert_eq!(
            tool_kind_and_title(&tool_name, &input),
            (kind, title),
            "{tool_name} with {input}"
        );
    }

    assert_eq!(tool_response_text(&json!("plain text")), "plain text");
    assert_eq!(tool_response_text(&json!({"a": 1})), "{\"a\":1}");
    Ok(())
}

fn assert_announces_shell_tool(update: &SessionUpdate, tool_id: &str, input: &Value) -> TestResult {
    let SessionUpdate::ToolCall(tool_call) = update else {
        return Err(format!("expected tool_call, got {update:?}").into());
    };
    assert_eq!(tool_call.tool_call_id.0.as_ref(), tool_id);
    assert_eq!(tool_call.status, ToolCallStatus::Pending);
    assert_eq!(tool_call.kind, ToolKind::Execute);
    assert_eq!(tool_call.raw_input.as_ref(), Some(input));
    Ok(())
}

fn assert_valid_wire_status(update: &SessionUpdate) -> TestResult {
    let value = serde_json::to_value(update)?;
    let status = value
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("missing");
    assert!(
        matches!(status, "pending" | "in_progress" | "completed" | "failed"),
        "wire status {status}"
    );
    Ok(())
}

#[tokio::test]
async fn pre_tool_announces_once_and_progress_and_complete_are_monotonic() -> TestResult {
    let (tools, mut receiver) = make_tools();
    let input = json!({"command": "ls", "description": "List"});

    tools.record_pre_tool("s1", "toolu_1", "Bash", &input).await;
    tools.record_pre_tool("s1", "toolu_1", "Bash", &input).await;
    let announced = collect_updates(&mut receiver);
    assert_eq!(
        announced.len(),
        1,
        "duplicate PreToolUse must not emit a second tool_call"
    );
    assert_announces_shell_tool(&announced[0], "toolu_1", &input)?;

    assert!(tools.mark_in_progress("toolu_1").await);
    assert!(
        !tools.mark_in_progress("toolu_1").await,
        "in_progress emitted once"
    );
    let output = Some(json!({"stdout": "file list"}));
    let completed = tools
        .complete_tool("toolu_1", false, "file list", output)
        .await;
    assert!(completed);
    let flipped = tools
        .complete_tool("toolu_1", true, "late failure", None)
        .await;
    assert!(!flipped, "closed tool cannot flip status");

    let rest = collect_updates(&mut receiver);
    assert_eq!(rest.len(), 2);
    for update in &rest {
        assert_valid_wire_status(update)?;
    }
    assert_eq!(tool_status(&rest[0]), Some(ToolCallStatus::InProgress));
    assert_eq!(tool_status(&rest[1]), Some(ToolCallStatus::Completed));
    Ok(())
}

#[tokio::test]
async fn denial_closes_failed_and_late_post_tool_cannot_reopen() {
    let (tools, mut receiver) = make_tools();
    tools
        .record_pre_tool("s1", "toolu_d", "Bash", &json!({"command": "rm -rf x"}))
        .await;
    assert!(
        tools
            .complete_tool("toolu_d", true, "The user declined this tool use.", None)
            .await
    );
    assert!(
        !tools
            .complete_tool("toolu_d", false, "late PostToolUse", None)
            .await
    );

    let updates = collect_updates(&mut receiver);
    assert_eq!(updates.len(), 2);
    assert_eq!(
        updates.last().and_then(tool_status),
        Some(ToolCallStatus::Failed)
    );
}

#[tokio::test]
async fn sweep_closes_open_tools_with_valid_wire_status() -> TestResult {
    let (tools, mut receiver) = make_tools();
    tools
        .record_pre_tool("s1", "t1", "Bash", &json!({"command": "1"}))
        .await;
    tools
        .record_pre_tool("s1", "t2", "Bash", &json!({"command": "2"}))
        .await;
    tools
        .record_pre_tool("s1", "t3", "Bash", &json!({"command": "3"}))
        .await;
    tools.mark_in_progress("t2").await;
    tools.complete_tool("t3", false, "done", None).await;
    let _ = collect_updates(&mut receiver);

    assert_eq!(tools.sweep_open("Cancelled").await, 2);
    assert_eq!(tools.sweep_open("Cancelled").await, 0);

    let updates = collect_updates(&mut receiver);
    assert_eq!(updates.len(), 2);
    assert_eq!(tool_status(&updates[0]), Some(ToolCallStatus::Failed));
    assert_eq!(tool_status(&updates[1]), Some(ToolCallStatus::Failed));
    Ok(())
}

#[tokio::test]
async fn a_call_refused_before_it_runs_is_pending_then_failed_once() -> TestResult {
    let (tools, mut receiver) = make_tools();
    let input = json!({"command": "bad"});
    let id = tools
        .bind_tool_use("toolu_refused", "Bash", &input, None)
        .await;
    assert_eq!(id.0.as_ref(), "toolu_refused");
    assert!(
        tools
            .complete_tool("toolu_refused", true, "Unknown tool", None)
            .await
    );
    assert!(
        !tools
            .complete_tool("toolu_refused", true, "Unknown tool", None)
            .await,
        "a second tool_result must not fail the call again"
    );

    let updates = collect_updates(&mut receiver);
    assert_eq!(updates.len(), 2);
    assert!(
        matches!(&updates[0], SessionUpdate::ToolCall(tool_call) if tool_call.tool_call_id == id && tool_call.status == ToolCallStatus::Pending)
    );
    assert!(
        matches!(&updates[1], SessionUpdate::ToolCallUpdate(tool_update) if tool_update.tool_call_id == id && tool_update.fields.status == Some(ToolCallStatus::Failed))
    );

    let _ = tools
        .bind_tool_use("toolu_bound", "Bash", &json!({}), None)
        .await;
    assert_eq!(
        tools
            .lookup_tool_id("toolu_bound")
            .map(|id| id.0.to_string()),
        Some("toolu_bound".to_owned())
    );
    assert_eq!(
        tools.lookup_tool_id("missing").map(|id| id.0.to_string()),
        None
    );
    Ok(())
}
