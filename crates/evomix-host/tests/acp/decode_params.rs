//! A request with wrong parameters says what is wrong, without repeating the values it carried.

use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_frames::error_code;
use crate::wire_session::WireSession;

fn message_of(reply: &Value) -> &str {
    reply
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

#[tokio::test]
async fn a_missing_field_is_named_in_the_error() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let reply = session.client.call("session/close", json!({})).await?;
    assert_eq!(error_code(&reply), Some(-32602), "{reply}");
    assert!(
        message_of(&reply).ends_with("missing field `sessionId`"),
        "{reply}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_wrong_mcp_servers_value_names_the_field() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let not_a_list = session
        .client
        .call("session/new", json!({"cwd": "/tmp", "mcpServers": "fs"}))
        .await?;
    assert_eq!(error_code(&not_a_list), Some(-32602), "{not_a_list}");
    assert!(
        message_of(&not_a_list).contains("mcpServers must be a list"),
        "{not_a_list}"
    );
    let wrong_field = session
        .client
        .call(
            "session/new",
            json!({"cwd": "/tmp", "mcpServers": [{"name": 5, "command": "/bin/true"}]}),
        )
        .await?;
    assert_eq!(error_code(&wrong_field), Some(-32602), "{wrong_field}");
    assert!(
        message_of(&wrong_field).contains("mcpServers[0]: name: "),
        "{wrong_field}"
    );
    let missing_field = session
        .client
        .call(
            "session/new",
            json!({"cwd": "/tmp", "mcpServers": [{"name": "fs"}]}),
        )
        .await?;
    assert_eq!(error_code(&missing_field), Some(-32602), "{missing_field}");
    assert!(
        message_of(&missing_field).contains("mcpServers[0]: missing field `command`"),
        "{missing_field}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_null_mcp_servers_list_is_the_empty_list() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let reply = session
        .client
        .call("session/new", json!({"cwd": "/tmp", "mcpServers": null}))
        .await?;
    assert!(reply.get("error").is_none(), "{reply}");
    assert!(reply["result"]["sessionId"].is_string(), "{reply}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_wrong_value_is_named_by_its_kind_and_never_repeated() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let private = format!("private-{}", "x".repeat(4096));
    let wrong_type = session
        .client
        .call(
            "session/prompt",
            json!({"sessionId": session.id, "prompt": private}),
        )
        .await?;
    assert_eq!(error_code(&wrong_type), Some(-32602), "{wrong_type}");
    let message = message_of(&wrong_type);
    assert!(
        message.ends_with("invalid type: string, expected a sequence"),
        "{message}"
    );
    assert!(!message.contains("private-"), "value repeated: {message}");

    let unknown_kind = session
        .client
        .call(
            "session/prompt",
            json!({"sessionId": session.id, "prompt": [{"type": "private-kind"}]}),
        )
        .await?;
    assert_eq!(error_code(&unknown_kind), Some(-32602), "{unknown_kind}");
    let message = message_of(&unknown_kind);
    assert!(
        message.contains("unknown variant, expected one of"),
        "{message}"
    );
    assert!(
        !message.contains("private-kind"),
        "value repeated: {message}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}
