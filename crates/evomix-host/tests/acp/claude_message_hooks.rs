//! When a message counts as taken: a hook or a transcript row of the message confirms it.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::ClaudeCodeDriver as ClaudeCode;
use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{FakeClaude, call, config, error_kind, error_message, new_session};
use crate::wire_frames::{error_code, has_method, session_update_indices, written_frames};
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
    // The work that the fake leaves running never stops, so the close waits out the stop window.
    client.shutdown_with_work_that_does_not_stop().await??;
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

#[tokio::test]
async fn the_transcript_row_of_the_message_says_taken_before_the_first_update() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    let capabilities = json!({"_meta": {"evomix/messageTaken": true}});
    client.initialize_with(json!(1), capabilities).await?;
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

    let frames = written_frames(&client)?;
    let taken = frames
        .iter()
        .position(|frame| has_method(frame, "_evomix/message_taken"))
        .ok_or("no _evomix/message_taken on the wire")?;
    assert_eq!(frames[taken]["params"], json!({"sessionId": id}));
    let first_update = session_update_indices(&frames)[0];
    assert!(
        taken < first_update,
        "the notice comes before the first update: {frames:?}"
    );
    assert_eq!(
        frames
            .iter()
            .filter(|frame| has_method(frame, "_evomix/message_taken"))
            .count(),
        1,
        "one notice for the message: {frames:?}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_update_of_the_answer_before_the_transcript_row_still_says_taken_first() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(
        fake.driver_with(&[("FAKE_CLAUDE_DISPLAY_BEFORE_ROW", "1")]),
        config(),
    );
    let capabilities = json!({"_meta": {"evomix/messageTaken": true}});
    client.initialize_with(json!(1), capabilities).await?;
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

    let frames = written_frames(&client)?;
    let taken = frames
        .iter()
        .position(|frame| has_method(frame, "_evomix/message_taken"))
        .ok_or("no _evomix/message_taken on the wire")?;
    let first_update = session_update_indices(&frames)[0];
    assert!(
        taken < first_update,
        "the notice comes before the first update: {frames:?}"
    );
    assert_eq!(
        frames[first_update]["params"]["update"]["content"]["text"], "Before the row.",
        "the update came before the transcript row: {frames:?}"
    );
    assert_eq!(
        frames
            .iter()
            .filter(|frame| has_method(frame, "_evomix/message_taken"))
            .count(),
        1,
        "one notice for the message: {frames:?}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
