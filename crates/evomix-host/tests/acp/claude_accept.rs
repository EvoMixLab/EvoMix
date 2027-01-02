//! A message Claude Code does not take at once: the send key goes out again until it does.

use std::sync::Arc;
use std::time::{Duration, Instant};

use evomix_host::ClaudeCodeDriver as ClaudeCode;
use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{
    FakeClaude, call, config, error_kind, error_message, gone_within, new_session,
};
use crate::claude_session::open_with;
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

/// Starts a session on `fake` whose driver ends Claude Code when it has not accepted a message
/// after `accept_timeout`.
async fn open_accepting(
    fake: &FakeClaude,
    extra: &[(&str, &str)],
    accept_timeout: Duration,
) -> TestResult<(WireClient, String)> {
    let driver =
        Arc::new(ClaudeCode::new(fake.environment_with(extra)).with_accept_timeout(accept_timeout));
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    Ok((client, id))
}

fn prompt_params(id: &str, text: &str) -> Value {
    json!({"sessionId": id, "prompt": [{"type": "text", "text": text}]})
}

#[tokio::test]
async fn a_key_claude_code_drops_is_pressed_again_until_the_message_goes_out() -> TestResult {
    let session = open_with(&[("FAKE_CLAUDE_DROP_KEYS", "2")]).await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "Hello from the fake.");
    assert_eq!(
        session.fake.events("dropped-key").len(),
        2,
        "the fake dropped the first two keys"
    );
    assert_eq!(
        session.fake.events("prompt").len(),
        1,
        "the message went out once"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_hook_of_work_claude_code_started_does_not_count_as_acceptance() -> TestResult {
    let fake = FakeClaude::new()?;
    let extra = [
        ("FAKE_CLAUDE_DROP_KEYS", "1"),
        ("FAKE_CLAUDE_STRAY_PROMPT", "1"),
    ];
    let (client, id) = open_accepting(&fake, &extra, Duration::from_secs(2)).await?;

    let reply = call(&client, "session/prompt", prompt_params(&id, "hello")).await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(fake.events("dropped-key").len(), 1);
    assert_eq!(
        fake.events("prompt").len(),
        1,
        "the key was pressed again after the hook of another prompt"
    );
    // The stray prompt's work never stops in the fake, so the close waits out the stop window.
    client.shutdown_with_work_that_does_not_stop().await??;
    Ok(())
}

#[tokio::test]
async fn work_claude_code_starts_itself_ends_while_the_message_is_still_being_sent() -> TestResult {
    let session = open_with(&[
        ("FAKE_CLAUDE_DROP_KEYS", "1"),
        ("FAKE_CLAUDE_OWN_WORK_ON_DROP", "1"),
    ])
    .await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "Own answer.Hello from the fake.");
    assert_eq!(session.fake.events("dropped-key").len(), 1);
    assert_eq!(
        session.fake.events("prompt").len(),
        1,
        "the message went out after the own work ended"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_message_not_accepted_in_time_ends_claude_code_and_fails_the_prompt() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_accepting(
        &fake,
        &[("FAKE_CLAUDE_NEVER_ACCEPT", "1")],
        Duration::from_secs(2),
    )
    .await?;
    let pid = fake.pid()?;

    let failed = call(&client, "session/prompt", prompt_params(&id, "hello")).await?;

    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    assert_eq!(
        error_kind(&failed),
        Some("message_not_accepted"),
        "{failed}"
    );
    assert!(
        error_message(&failed).contains("did not accept the message within 2 seconds"),
        "{failed}"
    );
    let detail = failed
        .pointer("/error/data/detail")
        .and_then(Value::as_str)
        .unwrap_or_default();
    assert!(
        detail.contains("did not accept the message within 2 seconds"),
        "the detail says what happened: {failed}"
    );
    assert!(
        !detail.contains("Close the session") && !detail.contains("send the message again"),
        "the detail has only facts; the advice is in the message: {failed}"
    );
    assert!(
        error_message(&failed).contains("Close the session, resume it"),
        "the message tells the person what to do: {failed}"
    );
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "claude is gone after the message was not accepted"
    );
    let later = call(&client, "session/prompt", prompt_params(&id, "again")).await?;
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
async fn an_agent_that_ends_before_the_message_is_accepted_fails_with_agent_ended() -> TestResult {
    let fake = FakeClaude::new()?;
    let extra = [
        ("FAKE_CLAUDE_NEVER_ACCEPT", "1"),
        ("FAKE_CLAUDE_EXIT_ON_DROP", "1"),
    ];
    let (client, id) = open_accepting(&fake, &extra, Duration::from_secs(30)).await?;

    let started = Instant::now();
    let failed = call(&client, "session/prompt", prompt_params(&id, "hello")).await?;

    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    assert_eq!(error_kind(&failed), Some("agent_ended"), "{failed}");
    assert!(
        error_message(&failed).contains("exit status: 3"),
        "{failed}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the end of Claude Code ends the prompt at once"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_agent_that_ends_during_acceptance_leaving_a_child_reports_agent_ended() -> TestResult {
    let fake = FakeClaude::new()?;
    let extra = [
        ("FAKE_CLAUDE_NEVER_ACCEPT", "1"),
        ("FAKE_CLAUDE_EXIT_ON_DROP", "1"),
        ("FAKE_CLAUDE_LEAVE_CHILD", "1"),
    ];
    let (client, id) = open_accepting(&fake, &extra, Duration::from_secs(30)).await?;

    let started = Instant::now();
    let failed = call(&client, "session/prompt", prompt_params(&id, "hello")).await?;

    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    assert_eq!(error_kind(&failed), Some("agent_ended"), "{failed}");
    assert!(
        error_message(&failed).contains("exit status: 3"),
        "{failed}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "the end of Claude Code ends the prompt: {:?}",
        started.elapsed()
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_message_claude_code_never_reads_fails_after_the_timeout() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_accepting(
        &fake,
        &[("FAKE_CLAUDE_STOP_READING", "1")],
        Duration::from_secs(1),
    )
    .await?;
    let pid = fake.pid()?;
    let long = "word ".repeat(6000);

    let started = Instant::now();
    let failed = call(&client, "session/prompt", prompt_params(&id, &long)).await?;

    assert_eq!(
        error_kind(&failed),
        Some("message_not_accepted"),
        "{failed}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the paste counts toward the timeout"
    );
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "claude is gone after the timeout"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn keys_that_cannot_be_written_end_claude_code_when_the_time_runs_out() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_accepting(
        &fake,
        &[("FAKE_CLAUDE_STOP_READING", "1")],
        Duration::from_secs(2),
    )
    .await?;
    let pid = fake.pid()?;
    // A paste that fits into the terminal's input queue (1,022 bytes on macOS, 11,776 on Linux)
    // and leaves room for the first send key only.
    let room = if cfg!(target_os = "macos") {
        1022
    } else {
        11776
    };
    let text = "x".repeat(room - 14);

    let started = Instant::now();
    let failed = call(&client, "session/prompt", prompt_params(&id, &text)).await?;

    assert_eq!(
        error_kind(&failed),
        Some("message_not_accepted"),
        "{failed}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the send keys count toward the timeout: {:?}",
        started.elapsed()
    );
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "claude is gone after the timeout"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
