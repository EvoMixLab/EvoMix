//! Starting Claude Code on a real terminal with a fake `claude`, and closing it.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{
    FakeClaude, NOT_SET_BY_PRODUCT, call, config, error_kind, error_message, is_running,
    new_session, settings_path,
};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn a_new_session_starts_claude_with_the_session_id_and_waits_until_it_can_take_a_message()
-> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;

    let result = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let session_id = result["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?;

    let start = fake.events("start");
    assert_eq!(start.len(), 1, "claude starts once");
    let options = &start[0]["options"];
    assert_eq!(
        options["session-id"], session_id,
        "the ACP session id is Claude's session id"
    );
    assert!(
        settings_path(&start[0]).ends_with("settings.json"),
        "the session's settings file is passed: {options}"
    );
    assert!(
        options["permission-mode"].is_null(),
        "no mode chosen: no --permission-mode"
    );
    assert_eq!(start[0]["unknown"], json!([]), "no other arguments");
    let cwd = std::fs::canonicalize(fake.dir.path())?;
    assert_eq!(
        start[0]["cwd"],
        cwd.to_string_lossy().as_ref(),
        "claude starts in the folder"
    );
    for name in NOT_SET_BY_PRODUCT {
        assert_eq!(start[0]["env"][name], json!(false), "{name} is not set");
    }
    let session_start = fake.events("session-start");
    assert_eq!(
        session_start[0]["status"],
        json!(0),
        "the SessionStart bridge reached the hook server"
    );
    fake.wait_ready().await?;
    assert_eq!(fake.events("raw")[0]["status"], json!(0));
    let answer = "\u{1b}]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\u{1b}\\";
    assert_eq!(fake.events("answered")[0]["text"], answer);

    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_chosen_permission_mode_and_model_are_passed_to_claude() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;

    let reply = call(
        &client,
        "session/new",
        json!({
            "cwd": fake.cwd()?,
            "mcpServers": [],
            "_meta": {"evomix/permissionMode": "manual", "evomix/model": "claude-test-model"}
        }),
    )
    .await?;
    assert!(reply.get("result").is_some(), "{reply}");

    let start = fake.events("start");
    assert_eq!(start[0]["options"]["permission-mode"], "manual");
    assert_eq!(start[0]["options"]["model"], "claude-test-model");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn mcp_servers_are_refused_for_now() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;

    let reply = call(
        &client,
        "session/new",
        json!({"cwd": fake.cwd()?, "mcpServers": [{"name": "fs", "command": "/bin/true"}]}),
    )
    .await?;
    assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    assert!(
        error_message(&reply).contains("MCP"),
        "the error says what is not supported: {reply}"
    );
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_claude_that_is_not_installed_is_reported_with_where_to_get_it() -> TestResult {
    let fake = FakeClaude::new()?;
    let environment = [("PATH", "/nonexistent")].into_iter().collect();
    let client = WireClient::start_with(
        std::sync::Arc::new(evomix_host::ClaudeCode::new(environment)),
        config(),
    );
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("claude_not_found"), "{reply}");
    let message = error_message(&reply);
    assert!(message.contains("claude"), "{reply}");
    assert!(
        message.contains("https://code.claude.com/docs/en/setup"),
        "{reply}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_claude_below_the_minimum_version_is_refused_with_both_versions() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_with(&[("FAKE_CLAUDE_VERSION", "2.1.334 (Claude Code)")]);
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("claude_version"), "{reply}");
    assert!(error_message(&reply).contains("2.1.334"), "{reply}");
    assert!(error_message(&reply).contains("2.1.335"), "{reply}");
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_claude_that_exits_before_ready_is_reported_with_its_output() -> TestResult {
    let fake = FakeClaude::new()?;
    let message = "No conversation found with session ID: 00000000-0000-4000-8000-000000000000";
    let driver = fake.driver_with(&[
        ("FAKE_CLAUDE_MODE", "exit-early"),
        ("FAKE_CLAUDE_EXIT_MESSAGE", message),
    ]);
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("startup_exited"), "{reply}");
    assert!(
        error_message(&reply).contains(message),
        "the error shows what claude wrote: {reply}"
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
async fn a_claude_that_never_sends_session_start_is_reported_as_not_ready_and_ended() -> TestResult
{
    let fake = FakeClaude::new()?;
    let driver = fake.driver_waiting(
        &[("FAKE_CLAUDE_MODE", "no-session-start")],
        Duration::from_secs(1),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("startup_not_ready"), "{reply}");
    assert!(
        error_message(&reply).contains("did not report that it started"),
        "{reply}"
    );
    let start = &fake.events("start")[0];
    let pid = fake.pid()?;
    assert!(
        !is_running(pid).await?,
        "the process is ended before the failed start answers"
    );
    assert!(
        !Path::new(settings_path(start)).exists(),
        "the settings file is removed after the failed start"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_claude_that_never_reports_that_it_can_take_a_message_is_not_ready() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_waiting(
        &[("FAKE_CLAUDE_MODE", "stay-line-mode")],
        Duration::from_secs(1),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("startup_not_ready"), "{reply}");
    assert!(
        error_message(&reply).contains("did not report that it can take a message"),
        "{reply}"
    );
    assert_eq!(
        fake.events("session-start")[0]["status"],
        json!(0),
        "SessionStart did arrive; in line mode Claude Code cannot read the answer"
    );
    assert!(
        !error_message(&reply).contains("CLAUDE_CODE_DISABLE_TERMINAL_TITLE"),
        "the question came, so the variable is not the cause: {reply}"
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
async fn a_session_start_for_another_session_is_not_readiness() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_waiting(
        &[("FAKE_CLAUDE_HOOK_SESSION_ID", "another-session")],
        Duration::from_secs(1),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("hooks_unreachable"), "{reply}");
    assert!(
        error_message(&reply).contains("no SessionStart hook for this session reached EvoMix"),
        "the hook arrived, for another session: {reply}"
    );
    assert_eq!(
        fake.events("session-start")[0]["status"],
        json!(0),
        "the hook reached the server, but it names another session"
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
async fn a_claude_that_never_asks_the_status_question_gets_an_error_naming_the_terminal_title_variable()
-> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_waiting(
        &[("FAKE_CLAUDE_MODE", "no-question")],
        Duration::from_secs(1),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("startup_not_ready"), "{reply}");
    assert!(
        error_message(&reply).contains("CLAUDE_CODE_DISABLE_TERMINAL_TITLE"),
        "the error names the variable that keeps Claude Code from reporting its state: {reply}"
    );
    let pid = fake.pid()?;
    assert!(
        !is_running(pid).await?,
        "claude is gone before the failed start answers"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
