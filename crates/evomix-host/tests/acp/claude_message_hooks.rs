//! When a message counts as taken: a hook or a transcript row of the message confirms it.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::ClaudeCodeDriver as ClaudeCode;
use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{FakeClaude, call, config, error_kind, error_message, new_session};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn a_hook_that_comes_after_the_working_report_in_time_is_accepted() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[("FAKE_CLAUDE_LATE_HOOK_MS", "300")]))
            .with_hooks_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();

    let reply = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(fake.events("prompt").len(), 1, "the message went out once");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn another_hook_after_the_working_report_stops_the_hooks_clock() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[("FAKE_CLAUDE_OTHER_HOOK", "1")]))
            .with_accept_timeout(Duration::from_secs(2))
            .with_hooks_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();

    let failed = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;

    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    assert_eq!(
        error_kind(&failed),
        Some("message_not_accepted"),
        "a hook reached EvoMix, so the hooks are not unreachable: {failed}"
    );
    assert!(
        fake.events("hook")
            .iter()
            .any(|entry| entry["name"] == "SubagentStart"),
        "another hook of Claude Code reached EvoMix"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_message_in_the_transcript_is_accepted_when_the_hook_text_differs() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[
            ("FAKE_CLAUDE_UNMATCHED_PROMPT", "1"),
            ("FAKE_CLAUDE_TURN_MS", "3000"),
        ]))
        .with_accept_timeout(Duration::from_secs(2))
        .with_hooks_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();

    let reply = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;

    assert_eq!(
        reply["result"]["stopReason"], "end_turn",
        "the message is in the transcript and the hooks reach EvoMix: {reply}"
    );
    assert_eq!(fake.events("prompt").len(), 1, "the message went out once");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_person_row_that_is_not_the_message_does_not_count_as_taken() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[
            ("FAKE_CLAUDE_NO_HTTP_HOOKS", "1"),
            ("FAKE_CLAUDE_NEVER_ACCEPT", "1"),
            ("FAKE_CLAUDE_WORKING_ON_DROP", "1"),
            ("FAKE_CLAUDE_FOREIGN_ROW", "1"),
        ]))
        .with_accept_timeout(Duration::from_secs(2))
        .with_hooks_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();

    let failed = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;

    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    assert_eq!(
        error_kind(&failed),
        Some("message_not_accepted"),
        "the person's row is not the message, so Claude Code had not taken it: {failed}"
    );
    let message = error_message(&failed);
    assert!(message.contains("send the message again"), "{failed}");
    assert!(!message.contains("had already taken it"), "{failed}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_row_that_claude_code_changed_is_still_the_message() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[
            ("FAKE_CLAUDE_UNMATCHED_PROMPT", "1"),
            ("FAKE_CLAUDE_CHANGED_ROW", "1"),
            ("FAKE_CLAUDE_TURN_MS", "3000"),
        ]))
        .with_accept_timeout(Duration::from_secs(2))
        .with_hooks_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();

    let reply = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello\tcafe\u{0301}"}]}),
    )
    .await?;

    assert_eq!(
        reply["result"]["stopReason"], "end_turn",
        "the changed row, wrapped in the paste tags, is still the message: {reply}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
