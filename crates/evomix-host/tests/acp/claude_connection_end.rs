//! A connection that ends during a turn: the turn stops as by Ctrl+C, and the Interrupt hook that answers it still reaches it.

use std::time::Duration;

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::ANSWER;
use crate::claude_session::{Session, open};
use crate::wire_frames::{has_method, written_frames};

/// Waits until the fake has taken `text` as its prompt.
async fn wait_for_prompt(session: &Session, text: &str) -> TestResult {
    let deadline = tokio::time::Instant::now() + ANSWER;
    while !session
        .fake
        .events("prompt")
        .iter()
        .any(|entry| entry["text"] == text)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the fake never took {text:?}").into());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(())
}

/// Waits until the fake has recorded its Interrupt hook, which Claude Code sends when Ctrl+C stops a turn, and returns
/// that record.
async fn wait_for_interrupt_hook(session: &Session) -> TestResult<Value> {
    let deadline = tokio::time::Instant::now() + ANSWER;
    loop {
        let record = session
            .fake
            .events("hook")
            .into_iter()
            .find(|entry| entry["name"] == "Interrupt");
        if let Some(record) = record {
            return Ok(record);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("the fake never recorded an Interrupt hook".into());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn a_connection_that_ends_during_a_turn_stops_it_and_its_interrupt_still_reaches_it()
-> TestResult {
    let session = open().await?;
    let pending = session
        .client
        .start_call(
            "session/prompt",
            session.prompt_params("running until ctrl-c"),
        )
        .await?;
    wait_for_prompt(&session, "running until ctrl-c").await?;

    // The input ends, so the turn stops as by Ctrl+C. The fake answers Ctrl+C with its Interrupt hook, which EvoMix
    // must still accept: a hook that is refused never reaches the turn.
    session.client.close_write().await?;
    let answer = pending.wait_within(ANSWER).await?;
    session.client.join_server().await??;

    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );
    // The fake records a hook once curl has finished with it, which can come after the answer.
    let interrupt = wait_for_interrupt_hook(&session).await?;
    assert_eq!(
        interrupt["status"],
        json!(0),
        "the interrupt hook was refused: {interrupt}"
    );
    let frames = written_frames(&session.client)?;
    let faults: Vec<_> = frames
        .iter()
        .filter(|frame| {
            has_method(frame, "_evomix/problem") && frame["params"]["kind"] == json!("hook_fault")
        })
        .collect();
    assert!(faults.is_empty(), "the turn lost its hook: {faults:?}");
    Ok(())
}
