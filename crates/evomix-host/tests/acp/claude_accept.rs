//! A message Claude Code does not take at once: the send key goes out again until it does.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::ClaudeCode;
use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{
    FakeClaude, call, config, error_kind, error_message, gone_within, new_session,
};
use crate::claude_session::open_with;
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn a_key_claude_code_drops_is_pressed_again_until_the_message_goes_out() -> TestResult {
    let session = open_with(&[("FAKE_CLAUDE_DROP_KEYS", "2")]).await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "Hello from the fake.");
    assert_eq!(
        session.fake.events("dropped-key").len(),
        2,
        "the fake dropped the first two keys"
    );
    assert_eq!(
        session.fake.events("prompt").len(),
        1,
        "the message went out once"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_message_not_accepted_in_time_ends_claude_code_and_fails_the_prompt() -> TestResult {
    let fake = FakeClaude::new()?;
    let driver = Arc::new(
        ClaudeCode::new(fake.environment_with(&[("FAKE_CLAUDE_NEVER_ACCEPT", "1")]))
            .with_accept_timeout(Duration::from_secs(1)),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    let pid = fake.pid()?;

    let failed = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    )
    .await?;
    assert_eq!(error_code(&failed), Some(-31000), "{failed}");
    assert_eq!(
        error_kind(&failed),
        Some("message_not_accepted"),
        "{failed}"
    );
    assert!(
        error_message(&failed).contains("did not accept the message within 1 seconds"),
        "{failed}"
    );
    let detail = failed
        .pointer("/error/data/detail")
        .and_then(|detail| detail.as_str())
        .unwrap_or_default();
    assert!(detail.contains("Resume the session"), "{failed}");
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "claude is gone after the message was not accepted"
    );

    let later = call(
        &client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "again"}]}),
    )
    .await?;
    assert_eq!(error_code(&later), Some(-32002), "{later}");
    assert!(
        error_message(&later).contains("Claude Code has ended"),
        "{later}"
    );
    let closed = call(&client, "session/close", json!({"sessionId": id})).await?;
    assert!(closed.get("result").is_some(), "{closed}");
    client.shutdown_and_join().await??;
    Ok(())
}
