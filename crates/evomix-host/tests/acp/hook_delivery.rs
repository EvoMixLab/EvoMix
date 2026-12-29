//! How hooks other than permission requests are answered, and how they reach the driver.

use std::time::{Duration, Instant};

use evomix_host::acp::{HookEvent, HookReceiver, HookReceiverConfig};
use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::{path_of, post_url, raw_http};
use crate::mock::MockPermissionChannel;
use crate::permission_hook::PostedHook;
use crate::receiver_setup::{LONG_EXPIRY, ReceiverSetup, receiver_config};

/// Pairs of an event and the body that Claude Code posts for it.
fn one_hook_of_each_kind() -> TestResult<Vec<(String, Value)>> {
    let hooks = json!([
        ["PreToolUse", {"session_id": "s-hooks", "hook_event_name": "PreToolUse", "tool_name": "Read", "tool_input": {"file_path": "/tmp/a"}, "tool_use_id": "toolu_pre"}],
        ["PostToolUse", {"session_id": "s-hooks", "hook_event_name": "PostToolUse", "tool_name": "Read", "tool_input": {"file_path": "/tmp/a"}, "tool_response": {"ok": true}, "tool_use_id": "toolu_pre", "duration_ms": 3}],
        ["PostToolUseFailure", {"session_id": "s-hooks", "hook_event_name": "PostToolUseFailure", "tool_name": "Bash", "tool_input": {"command": "false"}, "tool_use_id": "toolu_fail", "error": "exit 1", "is_interrupt": false}],
        ["MessageDisplay", {"prompt_id": "prompt-md-1", "session_id": "s-hooks", "turn_id": "turn-1", "message_id": "m-1", "index": 0, "final": true, "delta": ""}],
        ["Stop", {"session_id": "s-hooks", "stop_hook_active": false, "last_assistant_message": "all done"}],
        ["StopFailure", {"session_id": "s-hooks", "error": "rate_limit", "error_details": "429", "last_assistant_message": "API Error: rate limit"}],
        ["Interrupt", {"session_id": "s-hooks", "source": "user", "reason": "stop", "via": "terminal"}],
        ["SubagentStart", {"session_id": "s-hooks", "agent_id": "agent-1", "agent_type": "Explore"}],
        ["SubagentStop", {"session_id": "s-hooks", "stop_hook_active": false, "agent_id": "agent-1", "agent_type": "Explore", "last_assistant_message": "found"}],
        ["SessionStart", {"session_id": "s-hooks", "hook_event_name": "SessionStart", "source": "startup", "model": "test-model"}]
    ]);
    Ok(serde_json::from_value(hooks)?)
}

/// Checks the events of `one_hook_of_each_kind`, in the same order.
fn assert_events_carry_fields(received: &[HookEvent]) {
    assert!(
        matches!(&received[3], HookEvent::MessageDisplay(event) if event.is_final && event.delta.is_empty() && event.turn_id == "turn-1")
    );
    assert!(
        matches!(&received[4], HookEvent::Stop(event) if event.last_assistant_message.as_deref() == Some("all done"))
    );
    assert!(matches!(&received[5], HookEvent::StopFailure(event) if event.error == "rate_limit"));
    assert!(
        matches!(&received[6], HookEvent::Interrupt(event) if event.reason == "stop" && event.via.as_deref() == Some("terminal"))
    );
    assert!(
        matches!(&received[9], HookEvent::SessionStart(event) if event.session_id == "s-hooks" && event.source.as_deref() == Some("startup") && event.model.as_deref() == Some("test-model"))
    );
    assert_eq!(received[3].prompt_id(), Some("prompt-md-1"));
}

#[tokio::test]
async fn known_event_with_mistyped_field_answers_400_and_is_not_delivered() -> TestResult {
    let mut setup = ReceiverSetup::start("s-typed", LONG_EXPIRY).await?;
    let reply = setup.post("PostToolUse", &json!({"session_id": 7})).await?;
    assert_eq!(reply.status, 400, "{}", reply.body_text());
    assert!(
        setup.events.try_recv().is_err(),
        "a body that does not fit its event schema must not reach the driver"
    );

    let well_formed = setup
        .post("PostToolUse", &json!({"session_id": "s-typed"}))
        .await?;
    assert_eq!(well_formed.status, 200);
    assert!(
        tokio::time::timeout(Duration::from_secs(1), setup.events.recv())
            .await?
            .is_some(),
        "the session keeps delivering after a rejected body"
    );
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn non_permission_hooks_answer_200_empty_object_fast_and_deliver_typed_events() -> TestResult
{
    let mut setup = ReceiverSetup::start("s-hooks", LONG_EXPIRY).await?;
    let hooks = one_hook_of_each_kind()?;
    for (event, body) in &hooks {
        let start = Instant::now();
        let reply = setup.post(event, body).await?;
        let elapsed = start.elapsed();
        assert_eq!(reply.status, 200, "{event}: {}", reply.body_text());
        assert_eq!(reply.json()?, json!({}), "{event} must return {{}} body");
        // Loopback replies take well under a millisecond; the bound only catches a hook that blocks.
        assert!(
            elapsed < Duration::from_millis(500),
            "{event} took {elapsed:?}"
        );
    }

    let mut received = Vec::new();
    while let Ok(event) = setup.events.try_recv() {
        received.push(event);
    }
    assert_eq!(
        received.len(),
        hooks.len(),
        "one typed HookEvent per hook call"
    );
    assert_events_carry_fields(&received);

    // An empty body is no JSON object, so the server may refuse it but must not crash.
    let path = path_of(&setup.receiver.hook_url("PreToolUse"))?;
    if let Ok(reply) = raw_http(setup.receiver.port(), "POST", &path, None).await {
        assert!(reply.status >= 400 || reply.json().is_ok());
    }
    Ok(())
}

fn stop_body() -> Value {
    json!({"session_id": "s-full", "stop_hook_active": false})
}

/// A piece of a message that the transcript repeats, so losing it does no harm.
fn message_delta(index: u64, delta: &str) -> Value {
    json!({"session_id": "s-full", "turn_id": "t", "message_id": "m", "index": index, "final": false, "delta": delta})
}

/// Starts a receiver with room for two events, and posts two that nobody reads yet.
async fn setup_with_full_queue() -> TestResult<ReceiverSetup> {
    let config = HookReceiverConfig {
        pairing_wait: Duration::from_millis(10),
        ..receiver_config("s-full", Duration::from_secs(60))
    };
    let setup = ReceiverSetup::start_with(MockPermissionChannel::new(false), config, 2).await?;
    for agent_id in ["a0", "a1"] {
        let body = json!({"session_id": "s-full", "agent_id": agent_id, "agent_type": "Explore"});
        assert_eq!(setup.post("SubagentStart", &body).await?.status, 200);
    }
    assert!(setup.events.fault_reason().is_none());
    Ok(setup)
}

async fn assert_full_queue_keeps_later_events(setup: &ReceiverSetup) -> TestResult {
    let overflow = json!({"session_id": "s-full", "agent_id": "a-overflow"});
    assert_eq!(
        setup.post("SubagentStart", &overflow).await?.status,
        200,
        "a full queue holds the event behind the earlier ones instead of refusing it"
    );
    assert_eq!(setup.post("Stop", &stop_body()).await?.status, 200);
    for index in 0..2 {
        let delta = setup
            .post("MessageDisplay", &message_delta(index, "chunk"))
            .await?;
        assert_eq!(delta.status, 200);
        assert_eq!(delta.json()?, json!({}));
    }
    assert!(
        setup.events.fault_reason().is_none(),
        "queueing within the cap is not a fault"
    );
    Ok(())
}

async fn assert_permission_bypasses_queue(setup: &ReceiverSetup) -> TestResult {
    let hook = PostedHook::post(
        setup.receiver.hook_url("PermissionRequest"),
        json!({"session_id": "s-full", "tool_name": "Read", "tool_input": {"file_path": "/tmp/x"}}),
    );
    let received = setup.mock.next_permission().await?;
    setup.select_option(&received, "allow-once");
    assert_eq!(hook.decision().await?["behavior"], json!("allow"));
    Ok(())
}

#[tokio::test]
async fn hook_queue_full_keeps_every_event_in_arrival_order() -> TestResult {
    let mut setup = setup_with_full_queue().await?;
    assert_full_queue_keeps_later_events(&setup).await?;
    assert_permission_bypasses_queue(&setup).await?;

    for agent_id in ["a0", "a1", "a-overflow"] {
        let event = setup.events.recv().await.ok_or("queued event")?;
        assert!(matches!(&event, HookEvent::SubagentStart(hook) if hook.agent_id == agent_id));
    }
    assert!(matches!(
        setup.events.recv().await,
        Some(HookEvent::Stop(_))
    ));
    for index in 0..2 {
        let event = setup.events.recv().await.ok_or("queued render delta")?;
        assert!(matches!(&event, HookEvent::MessageDisplay(hook) if hook.index == index));
    }

    // Without a driver that reads events, every hook must be refused at once instead of blocking.
    drop(setup.events);
    let receiver = setup.receiver;
    let stop = post_url(&receiver.hook_url("Stop"), &stop_body()).await?;
    assert_eq!(
        stop.status, 503,
        "Stop with closed event stream must return 503"
    );
    let delta_url = receiver.hook_url("MessageDisplay");
    let delta = post_url(&delta_url, &message_delta(2, "late")).await?;
    assert_eq!(
        delta.status, 503,
        "a render delta on a closed event stream is refused, so the session faults"
    );
    receiver.close();
    Ok(())
}

/// The URL that the `SessionStart` command in the settings file posts to.
fn bridge_url(receiver: &HookReceiver) -> TestResult<String> {
    let settings = std::fs::read_to_string(receiver.settings_path())?;
    let settings: Value = serde_json::from_str(&settings)?;
    settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .and_then(|command| command.split('\'').nth(3))
        .map(str::to_owned)
        .ok_or_else(|| "bridge url in command".into())
}

#[tokio::test]
async fn session_start_resume_body_and_bridge_post_accepted_and_notification_omitted() -> TestResult
{
    let mut setup = ReceiverSetup::start("s-ss", LONG_EXPIRY).await?;
    let start_url = setup.receiver.hook_url("SessionStart");
    let bridge_url = bridge_url(&setup.receiver)?;
    assert_eq!(bridge_url, start_url);

    // A resumed session reports no model, but does report the state of its prompt cache.
    let resume_body = json!({
        "session_id": "s-ss", "transcript_path": "/tmp/t.jsonl", "cwd": "/tmp",
        "hook_event_name": "SessionStart", "source": "resume",
        "seconds_since_last_response": 42, "context_tokens": 12345,
        "prompt_cache_likely_expired": false, "estimated_cache_write_usd": 0.0123
    });
    let reply = post_url(&bridge_url, &resume_body).await?;
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.json()?,
        json!({}),
        "bridge curl stdout receives exact {{}} for clean no-op"
    );
    let event = tokio::time::timeout(Duration::from_secs(1), setup.events.recv())
        .await?
        .ok_or("session start event")?;
    assert!(
        matches!(&event, HookEvent::SessionStart(hook) if hook.source.as_deref() == Some("resume") && hook.model.is_none() && hook.extra.get("context_tokens") == Some(&json!(12345)))
    );

    let notification = json!({"session_id": "s-ss", "message": "hi"});
    assert_eq!(setup.post("Notification", &notification).await?.status, 404);

    let wrong_url = start_url.replacen("/hook/", "/hook/ffff", 1);
    if let Ok(reply) = post_url(&wrong_url, &resume_body).await {
        assert!(reply.status >= 400);
    }
    assert!(setup.events.try_recv().is_err());
    setup.receiver.close();
    Ok(())
}
