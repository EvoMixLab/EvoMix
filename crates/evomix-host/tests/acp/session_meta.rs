//! What the driver says about a session goes into `_meta` of its session response, unchanged.

use agent_client_protocol::v1::schema::Meta;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::wire_harness::WireClient;

const LOADED: &str = "meta-load-1";
const RESUMED: &str = "meta-resume-1";

fn agent_version() -> Value {
    json!({"evomix/agentVersion": {"version": "2.1.0", "tested": true, "newestTested": "2.1.3"}})
}

/// A connection whose driver gives `agent_version` for every session it starts.
async fn connection_giving_agent_version() -> TestResult<WireClient> {
    let driver = MockDriver::new();
    driver.give_session_meta(serde_json::from_value::<Meta>(agent_version())?);
    let client = WireClient::start(driver);
    client.initialize().await?;
    Ok(client)
}

fn params_for(session_id: &str) -> Value {
    json!({"sessionId": session_id, "cwd": "/tmp", "mcpServers": []})
}

#[tokio::test]
async fn session_new_says_the_driver_meta_unchanged() -> TestResult {
    let client = connection_giving_agent_version().await?;
    let reply = client
        .call("session/new", json!({"cwd": "/tmp", "mcpServers": []}))
        .await?;
    assert_eq!(reply["result"]["_meta"], agent_version(), "{reply}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn session_load_says_the_driver_meta_unchanged() -> TestResult {
    let client = connection_giving_agent_version().await?;
    let reply = client.call("session/load", params_for(LOADED)).await?;
    assert_eq!(reply["result"]["_meta"], agent_version(), "{reply}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn session_resume_says_the_driver_meta_unchanged() -> TestResult {
    let client = connection_giving_agent_version().await?;
    let reply = client.call("session/resume", params_for(RESUMED)).await?;
    assert_eq!(reply["result"]["_meta"], agent_version(), "{reply}");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_response_without_driver_meta_has_no_meta_key() -> TestResult {
    let client = WireClient::start(MockDriver::new());
    client.initialize().await?;
    let created = client
        .call("session/new", json!({"cwd": "/tmp", "mcpServers": []}))
        .await?;
    assert!(
        created["result"].get("_meta").is_none(),
        "session/new: {created}"
    );
    let loaded = client.call("session/load", params_for(LOADED)).await?;
    assert!(
        loaded["result"].get("_meta").is_none(),
        "session/load: {loaded}"
    );
    let resumed = client.call("session/resume", params_for(RESUMED)).await?;
    assert!(
        resumed["result"].get("_meta").is_none(),
        "session/resume: {resumed}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
