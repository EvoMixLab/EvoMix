//! `session/new`, and session starts that fail.

use std::sync::atomic::Ordering;
use std::time::Duration;

use evomix_host::acp::DriverError;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::mock_session::lock;
use crate::startup_settings::{assert_removed, last_attempted};
use crate::wire_frames::{error_code, error_session_id};
use crate::wire_harness::{WireClient, fast_config};

fn new_session_id(result: &Value) -> TestResult<&str> {
    assert!(
        result.get("modes").is_none(),
        "modes must be omitted on session/new: {result}"
    );
    assert!(
        result.get("configOptions").is_none(),
        "configOptions must be omitted: {result}"
    );
    let session_id = result
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or("sessionId missing")?;
    assert!(
        !session_id.is_empty() && session_id != "session",
        "fresh session id expected: {session_id}"
    );
    assert_eq!(session_id.len(), 36, "session id is RFC 4122 UUID string");
    Ok(session_id)
}

fn assert_driver_received_everything(record: &MockSessionRecord, session_id: &str) {
    assert_eq!(record.session_id.0.as_ref(), session_id);
    assert_eq!(record.cwd.to_string_lossy(), "/workspace/project");
    assert_eq!(record.model.as_deref(), Some("claude-test-model"));
    assert_eq!(record.permission_mode.as_deref(), Some("manual"));
    assert_eq!(record.mcp_servers.len(), 2);
    assert_eq!(record.mcp_servers[0].name, "fs");
    assert_eq!(
        record.mcp_servers[0].args,
        vec!["--root".to_owned(), "/tmp".to_owned()]
    );
    assert_eq!(record.mcp_servers[1].name, "plain");
    assert!(
        record.settings_existed_at_create,
        "settings file must exist before create_session"
    );
    assert!(
        record.settings_exists(),
        "settings file exists while session is open"
    );
}

async fn open_with_mode(client: &WireClient, permission_mode: &str) -> TestResult {
    client
        .new_session_with(json!({
            "cwd": "/tmp",
            "mcpServers": [],
            "_meta": {"evomix/permissionMode": permission_mode}
        }))
        .await?;
    Ok(())
}

/// Opens the sessions with the driver indices 1 and 2.
async fn assert_mode_choices_reach_the_driver(
    client: &WireClient,
    driver: &MockDriver,
) -> TestResult {
    client.new_session("/tmp").await?;
    let without_meta = driver.record(1)?;
    assert_eq!(
        without_meta.permission_mode, None,
        "without a chosen mode no flag is passed, so Claude Code starts in the person's own mode"
    );
    assert_eq!(without_meta.model, None);
    assert!(without_meta.mcp_servers.is_empty());

    open_with_mode(client, "default").await?;
    assert_eq!(
        driver.record(2)?.permission_mode.as_deref(),
        Some("manual"),
        "default is an alias for manual, never passed through"
    );
    Ok(())
}

async fn assert_invalid_params_are_rejected(client: &WireClient) -> TestResult {
    let bad_cases = [
        json!({"cwd": "/tmp", "mcpServers": [{"type": "http", "name": "h", "url": "http://127.0.0.1:1/mcp", "headers": []}]}),
        json!({"cwd": "/tmp", "mcpServers": [{"type": "sse", "name": "s", "url": "http://127.0.0.1:1/sse", "headers": []}]}),
        json!({"cwd": "/tmp", "mcpServers": [], "additionalDirectories": ["/tmp/extra"]}),
        json!({"mcpServers": []}),
        json!({"cwd": "relative/project", "mcpServers": []}),
        json!({"cwd": "/tmp", "mcpServers": [], "_meta": {"evomix/permissionMode": 42}}),
        json!({"cwd": "/tmp", "mcpServers": [], "_meta": {"evomix/permissionMode": "plan"}}),
        json!({"cwd": "/tmp", "mcpServers": [], "_meta": {"evomix/permissionMode": "auto"}}),
        json!({"cwd": "/tmp", "mcpServers": [], "_meta": {"evomix/permissionMode": "bypassPermissions"}}),
        json!({"cwd": "/tmp", "mcpServers": [], "_meta": {"evomix/permissionMode": "acceptEdits"}}),
        json!({"cwd": "/tmp", "mcpServers": [], "_meta": {"evomix/model": true}}),
    ];
    for params in bad_cases {
        let reply = client.call("session/new", params.clone()).await?;
        assert_eq!(error_code(&reply), Some(-32602), "{params}: {reply}");
    }
    Ok(())
}

async fn assert_failed_start_is_cleaned_up(client: &WireClient, driver: &MockDriver) -> TestResult {
    *lock(&driver.create_error) = Some(DriverError::session_not_found("cwd missing"));
    let failed = client
        .call(
            "session/new",
            json!({"cwd": "/nonexistent", "mcpServers": []}),
        )
        .await?;
    assert_eq!(error_code(&failed), Some(-32002), "{failed}");
    assert!(error_session_id(&failed).is_some());
    assert_removed(&last_attempted(driver)?, "session/new");
    Ok(())
}

#[tokio::test]
async fn session_new_validates_mcp_directories_meta_and_returns_no_modes() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client.initialize().await?;

    let result = client
        .new_session_with(json!({
            "cwd": "/workspace/project",
            "mcpServers": [
                {"type": "stdio", "name": "fs", "command": "/usr/bin/mcp-fs", "args": ["--root", "/tmp"], "env": [{"name": "K", "value": "V"}]},
                {"name": "plain", "command": "/bin/mcp2"}
            ],
            "_meta": {"evomix/model": "claude-test-model", "evomix/permissionMode": "manual"}
        }))
        .await?;
    let first = driver.record(0)?;
    assert_driver_received_everything(&first, new_session_id(&result)?);

    assert_mode_choices_reach_the_driver(&client, &driver).await?;
    assert_invalid_params_are_rejected(&client).await?;
    assert_eq!(
        driver.count(),
        3,
        "invalid session/new calls must not create driver sessions"
    );
    assert_failed_start_is_cleaned_up(&client, &driver).await?;

    client.shutdown_and_join().await??;
    Ok(())
}

fn assert_timeout_is_actionable(frame: &Value, method: &str) {
    assert_eq!(error_code(frame), Some(-31000), "{method} timeout: {frame}");
    assert_eq!(
        frame.pointer("/error/data/kind").and_then(Value::as_str),
        Some("startup_timeout"),
        "{method} timeout must carry its kind: {frame}"
    );
    let message = frame
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    for expected in ["did not finish starting", "stopped", "try again"] {
        assert!(
            message.contains(expected),
            "actionable timeout message names {expected:?}: {message}"
        );
    }
    let lowercase = message.to_lowercase();
    assert!(
        !lowercase.contains("hook/") && !message.contains("127.0.0.1:"),
        "message must not leak hook URL/token: {message}"
    );
    assert!(
        !frame.to_string().contains("/hook/"),
        "error frame never contains hook URL: {frame}"
    );
}

#[tokio::test]
async fn session_startup_readiness_timeout_answers_error_and_cleans_hooks_without_tokens()
-> TestResult {
    let driver = MockDriver::new();
    driver.hang_startup.store(true, Ordering::SeqCst);
    let mut config = fast_config();
    config.session_ready_timeout = Duration::from_millis(120);
    let client = WireClient::start_with(driver.clone(), config);
    client.initialize().await?;

    for (method, params) in [
        ("session/new", json!({"cwd": "/tmp", "mcpServers": []})),
        (
            "session/resume",
            json!({"sessionId": "res-timeout-1", "cwd": "/tmp", "mcpServers": []}),
        ),
        (
            "session/load",
            json!({"sessionId": "load-timeout-1", "cwd": "/tmp", "mcpServers": []}),
        ),
    ] {
        let attempts_before = lock(&driver.attempted_settings).len();
        let frame = client.call(method, params).await?;
        assert_timeout_is_actionable(&frame, method);
        assert_eq!(
            lock(&driver.attempted_settings).len(),
            attempts_before + 1,
            "{method} tried to start one session"
        );
        assert_removed(&last_attempted(&driver)?, method);
    }
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn wrong_mcp_servers_name_the_entry_and_field_that_is_wrong() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client.initialize().await?;
    let reply = client
        .call(
            "session/new",
            json!({
                "cwd": "/tmp",
                "mcpServers": [
                    {"name": "plain", "command": "/bin/mcp2"},
                    {"type": "http", "name": "h", "url": "http://127.0.0.1:1/mcp", "headers": []}
                ]
            }),
        )
        .await?;
    assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    let message = reply
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    assert!(
        message.contains("mcpServers[1].type is \"http\""),
        "{message}"
    );
    assert!(message.contains("stdio"), "{message}");
    assert_eq!(driver.count(), 0, "no driver session for a refused request");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_driver_that_panics_while_starting_answers_an_error() -> TestResult {
    let driver = MockDriver::new();
    driver.on_create(|_record| Box::pin(async { panic!("the driver panicked while starting") }));
    let client = WireClient::start(driver.clone());
    client.initialize().await?;
    let reply = client
        .call("session/new", json!({"cwd": "/tmp", "mcpServers": []}))
        .await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    let message = reply["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("panicked"), "{reply}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_start_stops_when_its_connection_ends() -> TestResult {
    let driver = MockDriver::new();
    let release = driver.hold_startups();
    let client = WireClient::start(driver.clone());
    client.initialize().await?;
    let _load = client
        .start_call(
            "session/load",
            json!({"sessionId": "load-stops", "cwd": "/tmp", "mcpServers": []}),
        )
        .await?;
    eventually(|| driver.load_entries() == 1).await?;
    client.close_write().await?;
    client.join_server().await??;
    release.send_replace(true);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        driver.count(),
        0,
        "the start was stopped when its connection ended"
    );
    Ok(())
}
