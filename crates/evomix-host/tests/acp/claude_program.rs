//! A driver given the program the host found does not look for `claude` or ask its version again.

use std::ops::RangeInclusive;
use std::sync::Arc;

use evomix_host::{Agent, ClaudeCode, Program, Setup, Step, Version};
use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{FakeClaude, call, config, error_kind, error_message, new_session};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn a_driver_given_the_found_program_does_not_ask_for_its_version_again() -> TestResult {
    let fake = FakeClaude::new()?;
    let program = Program::find::<AnyVersion>(fake.environment_with(&[])).await?;
    let driver = Arc::new(ClaudeCode::with_program(program));
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    assert_eq!(
        fake.events("version").len(),
        1,
        "only the host's find ran claude --version"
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
    let environment = fake.environment_with(&[("FAKE_CLAUDE_VERSION", "2.1.300 (Claude Code)")]);
    let program = Program::find::<AnyVersion>(environment).await?;
    let driver = Arc::new(ClaudeCode::with_program(program));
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

/// Finds the fake `claude` at any version, to hand the driver a program it has to check itself.
struct AnyVersion;

impl Agent for AnyVersion {
    const PROGRAM: &'static str = "claude";
    const LOWEST_VERSION: Version = Version::new(0, 0, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = false;
    const LONGEST_TEXT: usize = 0;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        Vec::new()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        Step::default()
    }

    fn send(&mut self, _messages: RangeInclusive<u64>, _text: &str) -> Step {
        Step::default()
    }

    fn receive(&mut self, _line: &str) -> Step {
        Step::default()
    }
}
