//! Settings that keep Claude Code's hooks from EvoMix: the driver says so and ends the process.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::ClaudeCode;
use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{
    FakeClaude, call, config, error_kind, error_message, gone_within, is_running, new_session,
};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn a_start_that_reports_idle_without_session_start_names_the_settings_that_block_hooks()
-> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_waiting(
        &[("FAKE_CLAUDE_MODE", "idle-no-session-start")],
        Duration::from_secs(1),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("hooks_unreachable"), "{reply}");
    let message = error_message(&reply);
    assert!(
        message.contains("no SessionStart hook for this session reached EvoMix"),
        "{reply}"
    );
    assert!(message.contains("disableAllHooks"), "{reply}");
    assert!(message.contains("allowManagedHooksOnly"), "{reply}");
    assert!(
        !message.contains("trust"),
        "no screen that waits for a person is named: {reply}"
    );
    assert_eq!(
        fake.events("ready").len(),
        1,
        "the terminal reported state=idle, so the missing SessionStart is the hooks"
    );
    let pid = fake.pid()?;
    assert!(
        !is_running(pid).await?,
        "claude is gone before the failed start answers"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_message_claude_code_works_on_without_its_hooks_fails_with_hooks_unreachable()
-> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[("FAKE_CLAUDE_NO_HTTP_HOOKS", "1")]))
            .with_hooks_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    let pid = fake.pid()?;

    let failed = call(
        &client,
        "session/prompt",
        json!({"sessionId": id.clone(), "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;

    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    assert_eq!(error_kind(&failed), Some("hooks_unreachable"), "{failed}");
    let message = error_message(&failed);
    assert!(message.contains("allowedHttpHookUrls"), "{failed}");
    assert!(message.contains("http://127.0.0.1:*"), "{failed}");
    assert!(
        message.contains("close the session and resume it"),
        "resume is refused until the session is closed: {failed}"
    );
    assert!(
        message.contains("had already taken it"),
        "Claude Code took the message, so it must not be sent again: {failed}"
    );
    assert!(
        fake.events("hook-blocked")
            .iter()
            .any(|entry| entry["name"] == "UserPromptSubmit"),
        "Claude Code worked on the message but its hook did not reach EvoMix"
    );
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "claude is gone after its hooks did not come"
    );
    let later = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "again"}]}),
    )
    .await?;
    assert_eq!(error_code(&later), Some(-32002), "{later}");
    client.shutdown_and_join().await??;
    Ok(())
}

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
async fn a_compaction_session_start_does_not_stop_the_hooks_clock() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[
            ("FAKE_CLAUDE_NO_HTTP_HOOKS", "1"),
            ("FAKE_CLAUDE_COMPACT_HOOK", "1"),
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
        Some("hooks_unreachable"),
        "SessionStart comes through the command bridge, so it says nothing about HTTP hooks: {failed}"
    );
    assert!(
        fake.events("session-start")
            .iter()
            .any(|entry| entry["source"] == "compact"),
        "the summary's SessionStart reached EvoMix"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_working_report_without_the_message_in_the_transcript_is_not_taken_as_taken() -> TestResult
{
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[
            ("FAKE_CLAUDE_NEVER_ACCEPT", "1"),
            ("FAKE_CLAUDE_WORKING_ON_DROP", "1"),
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
        "the message never reached the transcript, so Claude Code had not taken it: {failed}"
    );
    let message = error_message(&failed);
    assert!(
        message.contains("did not accept the message within 2 seconds"),
        "{failed}"
    );
    assert!(
        message.contains("send the message again"),
        "the message was never taken: {failed}"
    );
    assert!(
        !fake.events("dropped-key").is_empty(),
        "the send key was dropped"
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
async fn an_unreadable_line_leaves_the_message_unconfirmed() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[
            ("FAKE_CLAUDE_NEVER_ACCEPT", "1"),
            ("FAKE_CLAUDE_WORKING_ON_DROP", "1"),
            ("FAKE_CLAUDE_UNREADABLE_ON_DROP", "1"),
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
        "{failed}"
    );
    let message = error_message(&failed);
    assert!(
        message.contains("could not be read") && message.contains("cannot tell"),
        "the unreadable line could have been the message's row: {failed}"
    );
    assert!(
        !message.contains("send the message again"),
        "EvoMix cannot tell whether the message was taken: {failed}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
