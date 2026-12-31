use std::time::Duration;

use agent_client_protocol::v1::schema::{SessionId, SessionUpdate, ToolCallStatus};
use serde_json::json;
use tokio::sync::{mpsc, oneshot};

use super::{
    QueuedAction, ToolAction, enqueue_non_permission, parse_non_permission_event, spawn_tool_worker,
};
use crate::acp::hook_events::{hook_event_channel, hook_event_channel_with_budget};
use crate::acp::hook_types::{
    HookEvent, PostToolUseFailureHook, PostToolUseHook, PreToolUseHook, StopHook,
};
use crate::acp::outgoing::UpdateSender;
use crate::acp::tools::ToolHandle;

#[test]
fn refused_tool_action_delivers_no_event() {
    let (hook_events, mut stream) = hook_event_channel(8);
    let (updates, _update_receiver) = mpsc::channel(8);
    let tools = ToolHandle::new(
        SessionId::new("session-refused"),
        UpdateSender::from_channel(updates),
        Duration::from_millis(1),
    );
    let (tool_actions, _queued_actions) = mpsc::channel(1);
    assert!(
        tool_actions
            .try_send(QueuedAction::uncharged(ToolAction::Failed(
                PostToolUseFailureHook::default(),
            )))
            .is_ok()
    );
    let pre = PreToolUseHook {
        session_id: "session-refused".to_owned(),
        tool_use_id: "toolu_refused".to_owned(),
        tool_name: "Bash".to_owned(),
        tool_input: json!({"command": "ls"}),
        ..PreToolUseHook::default()
    };
    let accepted = enqueue_non_permission(
        &hook_events,
        &tool_actions,
        &tools,
        HookEvent::PreToolUse(pre),
        64,
    );
    assert!(!accepted, "a full tool queue refuses the event");
    assert!(
        stream.try_recv().is_err(),
        "a refused event is not delivered"
    );
    assert!(
        stream.fault_reason().is_some(),
        "the refusal is recorded as a session fault"
    );
}

#[tokio::test]
async fn a_barrier_is_answered_after_the_tool_actions_queued_before_it() {
    let (updates, mut update_receiver) = mpsc::channel(8);
    let tools = ToolHandle::new(
        SessionId::new("session-barrier"),
        UpdateSender::from_channel(updates),
        Duration::from_millis(1),
    );
    let (tool_actions, _worker) = spawn_tool_worker(tools);
    let pre = PreToolUseHook {
        session_id: "session-barrier".to_owned(),
        tool_use_id: "toolu_barrier".to_owned(),
        tool_name: "Bash".to_owned(),
        tool_input: json!({"command": "ls"}),
        ..PreToolUseHook::default()
    };
    assert!(
        tool_actions
            .send(QueuedAction::uncharged(ToolAction::Pre(pre)))
            .await
            .is_ok()
    );
    let (applied, done) = oneshot::channel();
    assert!(
        tool_actions
            .send(QueuedAction::uncharged(ToolAction::Barrier(applied)))
            .await
            .is_ok()
    );
    assert!(done.await.is_ok(), "the worker answers the barrier");
    assert!(
        matches!(update_receiver.try_recv(), Ok(SessionUpdate::ToolCall(_))),
        "the pre-tool call is announced before the barrier is answered"
    );
}

fn post_tool_use(tool_use_id: &str) -> HookEvent {
    HookEvent::PostToolUse(PostToolUseHook {
        session_id: "session-charge".to_owned(),
        tool_use_id: tool_use_id.to_owned(),
        ..PostToolUseHook::default()
    })
}

#[tokio::test]
async fn a_queued_tool_action_holds_its_bytes_until_it_is_applied() {
    // The event leaves the stream at once, but its tool action still holds its copy of the payload.
    let (hook_events, mut stream) = hook_event_channel_with_budget(8, 4096);
    let (updates, _update_receiver) = mpsc::channel(8);
    let tools = ToolHandle::new(
        SessionId::new("session-charge"),
        UpdateSender::from_channel(updates),
        Duration::from_millis(1),
    );
    let (tool_actions, _queued_actions) = mpsc::channel(8);
    assert!(enqueue_non_permission(
        &hook_events,
        &tool_actions,
        &tools,
        post_tool_use("toolu_first"),
        1000,
    ));
    assert!(stream.recv().await.is_some(), "the first event is taken");
    assert!(
        !enqueue_non_permission(
            &hook_events,
            &tool_actions,
            &tools,
            post_tool_use("toolu_second"),
            1000,
        ),
        "a second tool action does not fit while the first one still holds its bytes"
    );
}

#[tokio::test]
async fn a_permission_denial_fails_the_announced_tool_call()
-> Result<(), Box<dyn std::error::Error>> {
    let (hook_events, _stream) = hook_event_channel(8);
    let (updates, mut update_receiver) = mpsc::channel(8);
    let tools = ToolHandle::new(
        SessionId::new("session-denied"),
        UpdateSender::from_channel(updates),
        Duration::from_millis(1),
    );
    let (tool_actions, _worker) = spawn_tool_worker(tools.clone());
    let pre = PreToolUseHook {
        session_id: "session-denied".to_owned(),
        tool_use_id: "toolu_denied".to_owned(),
        tool_name: "Bash".to_owned(),
        tool_input: json!({"command": "make build"}),
        ..PreToolUseHook::default()
    };
    assert!(enqueue_non_permission(
        &hook_events,
        &tool_actions,
        &tools,
        HookEvent::PreToolUse(pre),
        64,
    ));
    let body = br#"{"session_id":"session-denied","tool_use_id":"toolu_denied","tool_name":"Bash","tool_input":{"command":"make build"},"reason":"denied by auto mode"}"#;
    let denial = parse_non_permission_event("PermissionDenied", body)
        .ok_or("PermissionDenied is parsed as a hook event")?;
    assert!(enqueue_non_permission(
        &hook_events,
        &tool_actions,
        &tools,
        denial,
        body.len(),
    ));
    let (applied, done) = oneshot::channel();
    assert!(
        tool_actions
            .send(QueuedAction::uncharged(ToolAction::Barrier(applied)))
            .await
            .is_ok()
    );
    assert!(done.await.is_ok(), "the worker answers the barrier");
    let mut last_update = None;
    while let Ok(update) = update_receiver.try_recv() {
        last_update = Some(update);
    }
    let Some(SessionUpdate::ToolCallUpdate(update)) = last_update else {
        return Err("the denial sends a ToolCallUpdate after the ToolCall".into());
    };
    assert_eq!(update.fields.status, Some(ToolCallStatus::Failed));
    assert_eq!(
        update.fields.raw_output,
        Some(json!({"reason": "denied by auto mode"}))
    );
    Ok(())
}

/// Waits until every tool action queued before this call has been applied.
async fn settle(tool_actions: &mpsc::Sender<QueuedAction>) -> Result<(), &'static str> {
    let (applied, done) = oneshot::channel();
    tool_actions
        .send(QueuedAction::uncharged(ToolAction::Barrier(applied)))
        .await
        .map_err(|_| "tool worker stopped")?;
    done.await.map_err(|_| "barrier was not answered")
}

/// The `(tool call id, status)` of every `tool_call_update` sent so far.
fn sent_updates(
    receiver: &mut mpsc::Receiver<SessionUpdate>,
) -> Vec<(String, Option<ToolCallStatus>)> {
    let mut sent = Vec::new();
    while let Ok(update) = receiver.try_recv() {
        if let SessionUpdate::ToolCallUpdate(update) = update {
            sent.push((update.tool_call_id.0.to_string(), update.fields.status));
        }
    }
    sent
}

#[tokio::test]
async fn a_turn_end_closes_only_the_open_calls_of_its_prompt()
-> Result<(), Box<dyn std::error::Error>> {
    let (hook_events, _stream) = hook_event_channel(16);
    let (updates, mut update_receiver) = mpsc::channel(16);
    let tools = ToolHandle::new(
        SessionId::new("session-scope"),
        UpdateSender::from_channel(updates),
        Duration::from_millis(1),
    );
    let (tool_actions, _worker) = spawn_tool_worker(tools.clone());
    for (tool_use_id, prompt_id) in [("toolu_turn", "prompt-a"), ("toolu_next", "prompt-b")] {
        let pre = PreToolUseHook {
            session_id: "session-scope".to_owned(),
            tool_use_id: tool_use_id.to_owned(),
            tool_name: "Bash".to_owned(),
            tool_input: json!({"command": "ls"}),
            prompt_id: Some(prompt_id.to_owned()),
            ..PreToolUseHook::default()
        };
        assert!(enqueue_non_permission(
            &hook_events,
            &tool_actions,
            &tools,
            HookEvent::PreToolUse(pre),
            64,
        ));
    }
    // The next prompt's call is already announced when the first prompt's turn-end hook is applied.
    let stop = StopHook {
        session_id: "session-scope".to_owned(),
        prompt_id: Some("prompt-a".to_owned()),
        ..StopHook::default()
    };
    assert!(enqueue_non_permission(
        &hook_events,
        &tool_actions,
        &tools,
        HookEvent::Stop(stop),
        64,
    ));
    settle(&tool_actions).await?;
    assert_eq!(
        sent_updates(&mut update_receiver),
        vec![("toolu_turn".to_owned(), Some(ToolCallStatus::Failed))],
        "the turn end fails only the open call of its own prompt"
    );

    let done = PostToolUseHook {
        session_id: "session-scope".to_owned(),
        tool_use_id: "toolu_next".to_owned(),
        prompt_id: Some("prompt-b".to_owned()),
        tool_response: json!("listed"),
        ..PostToolUseHook::default()
    };
    assert!(enqueue_non_permission(
        &hook_events,
        &tool_actions,
        &tools,
        HookEvent::PostToolUse(done),
        64,
    ));
    settle(&tool_actions).await?;
    assert_eq!(
        sent_updates(&mut update_receiver),
        vec![("toolu_next".to_owned(), Some(ToolCallStatus::Completed))],
        "the next prompt's call stayed open and completes normally"
    );
    Ok(())
}
