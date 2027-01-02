//! A cancelled start keeps its session id held until the Claude Code of that start has ended, so that a second Claude
//! Code cannot write into the same conversation while the first one still runs.

use std::time::Duration;

use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{ANSWER, FakeClaude, call, config, is_running, new_session};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

/// Never reports that it is ready, and ignores the stop signals: the watcher then waits about four seconds before it
/// kills the program, so the id stays held for that long.
const STAYS_RUNNING: [(&str, &str); 2] = [
    ("FAKE_CLAUDE_MODE", "no-question"),
    ("FAKE_CLAUDE_IGNORE_STOP", "1"),
];

#[tokio::test]
async fn a_cancelled_start_holds_its_session_id_until_claude_code_has_ended() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(fake.driver_with(&STAYS_RUNNING), config());
    client.initialize().await?;

    let cwd = fake.cwd()?;
    let pending = client.start_call("session/new", new_session(cwd)).await?;
    fake.wait_recorded("raw").await?;
    let pid = fake.pid()?;
    // The cancelled start never answers with its id, so the id comes from the program that was started with it.
    let session_id = fake.events("start")[0]["options"]["session-id"]
        .as_str()
        .ok_or("claude was started without a session id")?
        .to_owned();
    let resume = json!({"sessionId": session_id, "cwd": cwd, "mcpServers": []});

    client
        .send_notification("$/cancel_request", json!({"requestId": pending.id()}))
        .await?;
    let reply = pending.wait_within(ANSWER).await?;
    assert_eq!(error_code(&reply), Some(-32800), "{reply}");

    let refused = call(&client, "session/resume", resume.clone()).await?;
    assert_eq!(error_code(&refused), Some(-32600), "{refused}");
    assert!(
        is_running(pid).await?,
        "the refusal came while claude still ran"
    );
    assert_eq!(
        fake.events("start").len(),
        1,
        "no second claude starts while the first runs"
    );

    let mut freed = call(&client, "session/resume", resume.clone()).await?;
    for _ in 0..200 {
        if error_code(&freed) != Some(-32600) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        freed = call(&client, "session/resume", resume.clone()).await?;
    }
    assert_ne!(
        error_code(&freed),
        Some(-32600),
        "the id is still held after claude has ended: {freed}"
    );
    assert!(
        !is_running(pid).await?,
        "the id was freed while claude of the cancelled start still runs"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
