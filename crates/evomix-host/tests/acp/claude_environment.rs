//! The variables Claude Code runs with: what describes the terminal, and what stops a session.

use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{FakeClaude, call, config, error_message, new_session};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn claude_gets_the_terminals_variables_and_none_of_another_terminal() -> TestResult {
    let fake = FakeClaude::new()?;
    let extra = [
        ("TERM", "xterm"),
        ("TERM_PROGRAM", "Apple_Terminal"),
        ("TERM_PROGRAM_VERSION", "460"),
        ("ITERM_SESSION_ID", "w0t0p0"),
        ("KITTY_WINDOW_ID", "1"),
        ("ZELLIJ", "0"),
        ("TMUX", "/tmp/tmux-1/default,1,0"),
        ("LINES", "24"),
        ("COLUMNS", "80"),
        ("NO_COLOR", "1"),
        ("FORCE_COLOR", "1"),
        ("SSH_AUTH_SOCK", "/tmp/ssh.sock"),
        ("CLAUDE_CODE_ENTRYPOINT", "cli"),
        ("CLAUDECODE", "1"),
        ("CLAUDE_CODE_CHILD_SESSION", "1"),
        ("FAKE_CLAUDE_VERSION", "2.1.358 (Claude Code)"),
    ];
    let client = WireClient::start_with(fake.driver_with(&extra), config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert!(reply.get("result").is_some(), "{reply}");
    let start = fake.events("start");
    let env = &start[0]["env"];
    assert_eq!(start[0]["env_values"]["TERM"], "xterm-256color");
    assert_eq!(start[0]["env_values"]["COLORTERM"], "truecolor");
    for dropped in [
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
        "ITERM_SESSION_ID",
        "KITTY_WINDOW_ID",
        "ZELLIJ",
        "TMUX",
        "LINES",
        "COLUMNS",
    ] {
        assert_eq!(env[dropped], json!(false), "{dropped} must be dropped");
    }
    for kept in [
        "NO_COLOR",
        "FORCE_COLOR",
        "SSH_AUTH_SOCK",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDECODE",
        "CLAUDE_CODE_CHILD_SESSION",
    ] {
        assert_eq!(env[kept], json!(true), "{kept} must be passed through");
    }
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_session_that_would_keep_no_transcript_is_refused_with_the_variable_named() -> TestResult
{
    let fake = FakeClaude::new()?;
    let driver = fake.driver_with(&[("CLAUDE_CODE_SKIP_PROMPT_HISTORY", "1")]);
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;

    assert!(error_code(&reply).is_some(), "{reply}");
    assert!(
        error_message(&reply).contains("CLAUDE_CODE_SKIP_PROMPT_HISTORY"),
        "the error names the variable: {reply}"
    );
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_terminal_title_disabled_variable_is_refused_with_the_variable_named() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_with(&[("CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "1")]);
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;

    assert!(error_code(&reply).is_some(), "{reply}");
    assert!(
        error_message(&reply).contains("CLAUDE_CODE_DISABLE_TERMINAL_TITLE"),
        "the error names the variable: {reply}"
    );
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_child_session_variable_is_refused_before_2_1_337() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_with(&[("CLAUDE_CODE_CHILD_SESSION", "1")]);
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;

    assert!(error_code(&reply).is_some(), "{reply}");
    assert!(
        error_message(&reply).contains("CLAUDE_CODE_CHILD_SESSION"),
        "the error names the variable: {reply}"
    );
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_child_session_variable_is_kept_from_2_1_337() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_with(&[
        ("CLAUDE_CODE_CHILD_SESSION", "1"),
        ("FAKE_CLAUDE_VERSION", "2.1.337 (Claude Code)"),
    ]);
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert!(reply.get("result").is_some(), "{reply}");
    assert_eq!(
        fake.events("start")[0]["env"]["CLAUDE_CODE_CHILD_SESSION"],
        json!(true),
        "Claude Code keeps the variable from 2.1.337 on"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
