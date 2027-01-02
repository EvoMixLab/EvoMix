//! A connection that ends during a turn: the turn stops as by Ctrl+C, and the Interrupt hook that answers it still reaches it.

use std::time::{Duration, Instant};

use serde_json::json;

use crate::TestResult;
use crate::claude_fake::ANSWER;
use crate::claude_session::{Session, open};
use crate::wire_frames::{has_method, written_frames};

/// The turn must be answered before the cancel's fallback ends Claude Code (`FALLBACK` in
/// `src/claude_code/cancel.rs`). An Interrupt hook that reaches the turn answers it at once.
const ANSWERED_BEFORE_FALLBACK: Duration = Duration::from_millis(2500);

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

    // The input ends, so the turn stops as by Ctrl+C. The fake answers Ctrl+C with its
    // Interrupt hook, which EvoMix must still accept. The fake records a hook only after curl
    // has finished with it, which can be after the fake is stopped, so the answer's timing and
    // the keys pressed stand for the hook instead.
    let ended = Instant::now();
    session.client.close_write().await?;
    let answer = pending.wait_within(ANSWER).await?;
    let answered_after = ended.elapsed();
    session.client.join_server().await??;

    assert_eq!(
        answer["result"]["stopReason"],
        json!("cancelled"),
        "{answer}"
    );
    assert!(
        answered_after < ANSWERED_BEFORE_FALLBACK,
        "answered after {answered_after:?}, so the Interrupt hook did not answer it: {answer}"
    );
    let keys: Vec<String> = session
        .fake
        .events("key")
        .iter()
        .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
        .collect();
    let ctrl_c = keys.iter().filter(|name| name.as_str() == "ctrl-c").count();
    assert_eq!(ctrl_c, 1, "Ctrl+C was pressed once: {keys:?}");
    assert!(
        !keys.iter().any(|name| name.as_str() == "esc"),
        "no Esc went out, because the Interrupt hook answered first: {keys:?}"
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
