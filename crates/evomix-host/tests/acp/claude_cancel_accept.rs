//! A cancel that comes before Claude Code has accepted the message: the driver keeps pressing the
//! send key until it does and then stops the turn; a message that is never accepted ends Claude
//! Code after the accept timeout, without a stop key.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::ClaudeCodeDriver as ClaudeCode;
use serde_json::json;

use crate::TestResult;
use crate::claude_cancel::{key_names, now_seconds, times_of, wait_for_keys};
use crate::claude_fake::{
    ANSWER, FakeClaude, call, config, error_message, gone_within, new_session,
};
use crate::claude_session::{Session, open_with};
use crate::wire_frames::error_code;
use crate::wire_harness::{PendingResponse, WireClient};

/// Waits until the fake has dropped `count` send keys, so the message is not accepted yet.
async fn wait_for_dropped_keys(fake: &FakeClaude, count: usize) -> TestResult {
    let deadline = tokio::time::Instant::now() + ANSWER;
    while fake.events("dropped-key").len() < count {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the fake never dropped {count} send keys").into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok(())
}

/// Starts the running prompt, waits for the first dropped send key and sends the cancel. Returns
/// the pending prompt and when the cancel went out.
async fn cancel_while_not_accepted(session: &Session) -> TestResult<(PendingResponse, f64)> {
    let pending = session
        .client
        .start_call(
            "session/prompt",
            session.prompt_params("running until ctrl-c"),
        )
        .await?;
    wait_for_dropped_keys(&session.fake, 1).await?;
    let sent = now_seconds();
    session
        .client
        .send_notification("session/cancel", json!({"sessionId": session.id}))
        .await?;
    Ok((pending, sent))
}

#[tokio::test]
async fn a_cancel_before_acceptance_keeps_pressing_until_accepted_then_stops_the_turn() -> TestResult
{
    let session = open_with(&[("FAKE_CLAUDE_DROP_KEYS", "3")]).await?;
    let (pending, sent) = cancel_while_not_accepted(&session).await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert_eq!(session.spoken(), "Half answer, then the rest.");
    assert_eq!(
        session.fake.events("dropped-key").len(),
        3,
        "the driver kept pressing the send key after the cancel"
    );
    let prompts = session.fake.events("prompt");
    assert_eq!(prompts.len(), 1, "the message went out once");
    let accepted = prompts[0]["t"].as_f64().ok_or("the prompt has no time")?;
    assert!(
        accepted > sent,
        "the message was accepted {:.3} s before the cancel",
        sent - accepted
    );
    let pressed = times_of(&session, "ctrl-c");
    assert_eq!(pressed.len(), 1, "{:?}", key_names(&session));
    assert!(
        pressed[0] >= accepted,
        "Ctrl+C came {:.3} s before the message was accepted",
        accepted - pressed[0]
    );
    assert!(
        times_of(&session, "esc").is_empty(),
        "{:?}",
        key_names(&session)
    );
    wait_for_keys(&session, "ctrl-k", 1).await?;
    assert_eq!(
        times_of(&session, "ctrl-u").len(),
        12,
        "{:?}",
        key_names(&session)
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancel_before_acceptance_ends_claude_code_when_the_message_is_not_accepted_in_time()
-> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(ClaudeCode::new(
        fake.environment_with(&[("FAKE_CLAUDE_DROP_KEYS", "16")]),
    ));
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    let pid = fake.pid()?;
    let pending = client
        .start_call(
            "session/prompt",
            json!({"sessionId": id, "prompt": [{"type": "text", "text": "running until ctrl-c"}]}),
        )
        .await?;
    wait_for_dropped_keys(&fake, 1).await?;
    let sent = now_seconds();
    client
        .send_notification("session/cancel", json!({"sessionId": id}))
        .await?;
    let reply = pending.wait_within(ANSWER).await?;
    let elapsed = now_seconds() - sent;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert!(
        (2.5..4.5).contains(&elapsed),
        "Claude Code was ended 3 s after the cancel, not after {elapsed:.2} s"
    );
    let key_events = fake.events("key");
    let keys: Vec<&str> = key_events
        .iter()
        .filter_map(|entry| entry["name"].as_str())
        .collect();
    assert!(keys.is_empty(), "a stop key went out: {keys:?}");
    assert!(
        fake.events("prompt").is_empty(),
        "the message was never accepted"
    );
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "Claude Code still runs"
    );
    let later = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;
    assert_eq!(error_code(&later), Some(-32002), "{later}");
    assert!(
        error_message(&later).contains("Claude Code has ended"),
        "{later}"
    );
    let closed = call(&client, "session/close", json!({"sessionId": id})).await?;
    assert!(closed.get("result").is_some(), "{closed}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_message_never_accepted_ends_claude_code_without_a_stop_key() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[("FAKE_CLAUDE_NEVER_ACCEPT", "1")]))
            .with_accept_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    let pid = fake.pid()?;
    let pending = client
        .start_call(
            "session/prompt",
            json!({"sessionId": id, "prompt": [{"type": "text", "text": "running until ctrl-c"}]}),
        )
        .await?;
    wait_for_dropped_keys(&fake, 1).await?;
    client
        .send_notification("session/cancel", json!({"sessionId": id}))
        .await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    let events = fake.events("key");
    let keys: Vec<&str> = events
        .iter()
        .filter_map(|entry| entry["name"].as_str())
        .collect();
    assert!(keys.is_empty(), "a stop key went out: {keys:?}");
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "Claude Code still runs"
    );
    let later = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;
    assert_eq!(error_code(&later), Some(-32002), "{later}");
    assert!(
        error_message(&later).contains("Claude Code has ended"),
        "{later}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
