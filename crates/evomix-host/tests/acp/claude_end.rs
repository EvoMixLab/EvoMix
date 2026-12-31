//! Claude Code ending by itself, in a turn and between two turns.

use std::time::Duration;

use serde_json::Value;

use crate::TestResult;
use crate::claude_fake::gone_within;
use crate::claude_session::{Session, error_kind, error_message, open_with};
use crate::wire_frames::error_code;

#[tokio::test]
async fn claude_that_ends_in_a_turn_first_sends_what_the_transcript_has_then_ends_the_prompt()
-> TestResult {
    let session = open_with(&[("FAKE_CLAUDE_MODE", "exit-mid-turn")]).await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("agent_ended"), "{reply}");
    let message = error_message(&reply);
    assert!(message.contains("exit status: 3"), "{message}");
    assert!(message.contains("fake stopped"), "{message}");
    assert_eq!(session.texts("agent_thought_chunk"), ["Half a thought."]);
    assert_eq!(session.spoken(), "Before the crash. After the crash.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn claude_that_ends_between_turns_makes_the_session_closed() -> TestResult {
    let session = open_with(&[("FAKE_CLAUDE_MODE", "exit-after-turn")]).await?;
    let reply = session.prompt("hello").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let watcher = session.fake.parent_pid()?;
    session.fake.wait_recorded("exited").await?;
    assert!(
        gone_within(watcher, Duration::from_secs(10)).await?,
        "the watcher is gone"
    );

    let reply = prompt_until_ended(&session).await?;
    assert_eq!(error_code(&reply), Some(-32002), "{reply}");
    assert!(
        error_message(&reply).contains("Claude Code has ended"),
        "{reply}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// Sends a prompt until the driver has noticed that Claude Code ended; a prompt written while the
/// terminal is already gone fails at the write, and one in flight when the end came ends with it.
async fn prompt_until_ended(session: &Session) -> TestResult<Value> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let reply = session.prompt("again").await?;
        let waiting = matches!(error_kind(&reply), Some("write_failed" | "agent_ended"));
        if !waiting || tokio::time::Instant::now() >= deadline {
            return Ok(reply);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
