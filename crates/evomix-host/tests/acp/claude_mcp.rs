//! MCP servers a session's request names: its stdio servers go into a private `--mcp-config` file.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{FakeClaude, call, config, error_message, new_session, settings_path};
use crate::claude_session::{open, open_with, resume_params};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn stdio_mcp_servers_are_written_to_a_private_config_file_passed_to_claude() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;
    let reply = call(
        &client,
        "session/new",
        json!({"cwd": fake.cwd()?, "mcpServers": [
            {"name": "fs", "command": "/bin/true", "args": ["--root", "/tmp"], "env": [{"name": "TOKEN", "value": "secret"}]},
            {"name": "plain", "command": "/bin/false"}
        ]}),
    )
    .await?;
    assert!(reply.get("result").is_some(), "{reply}");

    let start = &fake.events("start")[0];
    let path = start["options"]["mcp-config"]
        .as_str()
        .ok_or("no --mcp-config")?;
    assert_eq!(
        Path::new(path).parent(),
        Path::new(settings_path(start)).parent(),
        "the config stands next to the settings file"
    );
    let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the config is private");
    let config: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    assert_eq!(
        config,
        json!({"mcpServers": {
            "fs": {"command": "/bin/true", "args": ["--root", "/tmp"], "env": {"TOKEN": "secret"}},
            "plain": {"command": "/bin/false", "args": [], "env": {}}
        }})
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_session_without_mcp_servers_passes_no_mcp_config() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert!(reply.get("result").is_some(), "{reply}");
    let start = &fake.events("start")[0];
    assert!(start["options"].get("mcp-config").is_none(), "{start}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn two_mcp_servers_with_one_name_are_refused() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;
    let reply = call(
        &client,
        "session/new",
        json!({"cwd": fake.cwd()?, "mcpServers": [
            {"name": "fs", "command": "/bin/true"},
            {"name": "fs", "command": "/bin/false"}
        ]}),
    )
    .await?;
    assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    assert!(error_message(&reply).contains("`fs` twice"), "{reply}");
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn one_variable_named_twice_in_a_server_is_refused() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize().await?;
    let reply = call(
        &client,
        "session/new",
        json!({"cwd": fake.cwd()?, "mcpServers": [
            {"name": "fs", "command": "/bin/true", "env": [
                {"name": "TOKEN", "value": "a"},
                {"name": "TOKEN", "value": "b"}
            ]}
        ]}),
    )
    .await?;
    assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    assert!(error_message(&reply).contains("`TOKEN` twice"), "{reply}");
    assert!(fake.events("start").is_empty(), "claude never starts");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_resumed_session_gets_the_servers_of_its_own_request() -> TestResult {
    let session = open().await?;
    let first = session.prompt("hello").await?;
    assert_eq!(first["result"]["stopReason"], "end_turn", "{first}");
    call(
        &session.client,
        "session/close",
        json!({"sessionId": session.id}),
    )
    .await?;
    let mut params = resume_params(&session, &session.id)?;
    params["mcpServers"] = json!([{"name": "fs", "command": "/bin/true"}]);
    let reply = call(&session.client, "session/resume", params).await?;
    assert!(reply.get("result").is_some(), "{reply}");
    let starts = session.fake.events("start");
    assert_eq!(starts.len(), 2, "a second claude started: {starts:?}");
    let path = starts[1]["options"]["mcp-config"]
        .as_str()
        .ok_or("no --mcp-config on resume")?;
    let config: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    assert_eq!(
        config,
        json!({"mcpServers": {"fs": {"command": "/bin/true", "args": [], "env": {}}}})
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn mcp_servers_that_fail_to_connect_do_not_hold_up_the_turn() -> TestResult {
    let session = open_with(&[("FAKE_CLAUDE_MCP_FAILED", "1")]).await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "Hello from the fake.");
    session.client.shutdown_and_join().await??;
    Ok(())
}
