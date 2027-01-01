//! A driver given the program the host found does not look for `claude` or ask its version again.

use std::sync::Arc;

use evomix_host::{ClaudeCodeDriver as ClaudeCode, Version};
use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{
    FakeClaude, call, config, error_kind, error_message, new_session, programs,
};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn a_driver_given_the_found_program_does_not_ask_for_its_version_again() -> TestResult {
    let fake = FakeClaude::new()?;
    let environment = fake.environment_with(&[]);
    let driver = Arc::new(ClaudeCode::with_program(
        programs().join("claude"),
        Version::new(2, 1, 335),
        environment,
    ));
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    assert!(
        fake.events("version").is_empty(),
        "claude --version ran again"
    );
    assert_eq!(fake.events("start").len(), 1, "claude starts once");

    let reply = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_driver_without_a_found_program_asks_claude_for_its_version() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert!(reply.get("result").is_some(), "{reply}");
    assert_eq!(
        fake.events("version").len(),
        1,
        "the driver looked for claude itself"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_found_program_below_the_lowest_version_is_refused() -> TestResult {
    let fake = FakeClaude::new()?;
    let environment = fake.environment_with(&[]);
    let driver = Arc::new(ClaudeCode::with_program(
        programs().join("claude"),
        Version::new(2, 1, 300),
        environment,
    ));
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("claude_version"), "{reply}");
    let message = error_message(&reply);
    assert!(message.contains("2.1.300"), "{reply}");
    assert!(message.contains("2.1.335"), "{reply}");
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}
