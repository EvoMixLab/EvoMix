use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_harness::WireClient;

fn assert_only_supported_capabilities(capabilities: &Value) {
    assert_eq!(capabilities["loadSession"], json!(true));
    assert_eq!(
        capabilities["promptCapabilities"],
        json!({"image": false, "audio": false, "embeddedContext": false})
    );
    let session = &capabilities["sessionCapabilities"];
    assert_eq!(session["close"], json!({}));
    assert_eq!(session["resume"], json!({}));
    for omitted in [
        "options",
        "list",
        "delete",
        "additionalDirectories",
        "systemPrompt",
        "fork",
        "title",
    ] {
        assert!(
            session.get(omitted).is_none(),
            "{omitted} must not be advertised"
        );
    }
    if let Some(mcp) = capabilities.get("mcpCapabilities") {
        assert_eq!(mcp["http"], json!(false));
        assert_eq!(mcp["sse"], json!(false));
        assert!(mcp.get("acp").is_none());
    }
}

#[tokio::test]
async fn initialize_advertises_exact_v1_capabilities_and_agent_info() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    let reply = client.initialize().await?;
    assert_eq!(reply.get("id").and_then(Value::as_i64), Some(1));
    assert!(reply.get("error").is_none(), "initialize failed: {reply}");
    let result = reply.get("result").ok_or("missing initialize result")?;
    assert_eq!(result["protocolVersion"], json!(1));
    assert_eq!(result["authMethods"], json!([]));
    assert_eq!(result["agentInfo"]["name"], json!("evomix-claude-code"));
    assert_eq!(
        result["agentInfo"]["version"],
        json!(env!("CARGO_PKG_VERSION"))
    );
    assert_only_supported_capabilities(&result["agentCapabilities"]);
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn initialize_negotiates_requested_versions_and_rejects_invalid_versions() -> TestResult {
    for version in [json!(1), json!(2), json!(99)] {
        let driver = MockDriver::new();
        let client = WireClient::start(driver.clone());
        let reply = client.initialize_with(version.clone(), json!({})).await?;
        assert_eq!(
            reply["result"]["protocolVersion"],
            json!(1),
            "version {version}"
        );
        client.shutdown_and_join().await??;
    }

    let invalid_params_cases = [
        json!({"clientCapabilities": {}}),
        json!({"protocolVersion": Value::Null, "clientCapabilities": {}}),
        json!({"protocolVersion": "1", "clientCapabilities": {}}),
        json!({"protocolVersion": -1, "clientCapabilities": {}}),
        json!({"protocolVersion": 70000, "clientCapabilities": {}}),
        json!({"protocolVersion": true, "clientCapabilities": {}}),
    ];
    for params in invalid_params_cases {
        let driver = MockDriver::new();
        let client = WireClient::start(driver.clone());
        let reply = client.call("initialize", params.clone()).await?;
        assert_eq!(
            reply.pointer("/error/code").and_then(Value::as_i64),
            Some(-32602),
            "params {params}: {reply}"
        );
        assert!(reply.get("result").is_none());
        client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn requests_before_initialize_answer_minus_32600_and_handshake_still_works() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());

    let early_new = client
        .call("session/new", json!({"cwd": "/tmp", "mcpServers": []}))
        .await?;
    assert_eq!(
        early_new.pointer("/error/code").and_then(Value::as_i64),
        Some(-32600),
        "{early_new}"
    );
    let early_unknown = client.call("totally/unknown", json!({})).await?;
    assert_eq!(
        early_unknown.pointer("/error/code").and_then(Value::as_i64),
        Some(-32600)
    );
    let early_prompt = client
        .call("session/prompt", json!({"sessionId": "x", "prompt": []}))
        .await?;
    assert_eq!(
        early_prompt.pointer("/error/code").and_then(Value::as_i64),
        Some(-32600)
    );
    assert_eq!(
        driver.count(),
        0,
        "pre-initialize session/new must never create a session"
    );

    let init = client.initialize().await?;
    assert_eq!(init["result"]["protocolVersion"], json!(1));
    let after = client.new_session("/tmp").await?;
    assert!(after.get("sessionId").and_then(Value::as_str).is_some());
    client.shutdown_and_join().await??;
    Ok(())
}

const UNSUPPORTED_METHODS: [&str; 27] = [
    "session/set_mode",
    "session/options",
    "session/set_config_option",
    "session/list",
    "session/delete",
    "session/set_title",
    "session/fork",
    "session/archive",
    "session/unarchive",
    "authenticate",
    "logout",
    "auth/status",
    "fs/read_text_file",
    "fs/write_text_file",
    "terminal/create",
    "terminal/output",
    "elicitation/create",
    "_custom",
    "_meta/foo",
    "session/unknown",
    "session/load_unstable",
    "unstable/session/new",
    "session/cancel",
    "session/request_permission",
    "session/update",
    "totally-made-up-method",
    "",
];

#[tokio::test]
async fn unadvertised_and_unstable_methods_answer_minus_32601() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client.initialize().await?;

    for method in UNSUPPORTED_METHODS {
        let reply = client.call(method, json!({})).await?;
        assert_eq!(
            reply.pointer("/error/code").and_then(Value::as_i64),
            Some(-32601),
            "{method}: {reply}"
        );
        assert!(
            reply.get("result").is_none(),
            "{method} must never return result: {reply}"
        );
    }
    assert_eq!(driver.count(), 0);
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn malformed_json_line_does_not_break_connection() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver.clone());
    client.send_text_line("{this is not json").await?;
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let init = client.initialize().await?;
    assert_eq!(init["result"]["protocolVersion"], json!(1));
    let lines = client.raw_lines();
    for line in &lines {
        assert!(
            !line.starts_with("INVALID_JSON"),
            "server emitted non-JSON line: {line}"
        );
    }
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn initialize_captures_client_capabilities_for_elicitation() -> TestResult {
    let driver = MockDriver::new();
    let client = WireClient::start(driver);
    let reply = client
        .initialize_with(json!(1), json!({"elicitation": {"form": {}}}))
        .await?;
    assert_eq!(reply["result"]["protocolVersion"], json!(1));
    client.shutdown_and_join().await??;
    Ok(())
}
