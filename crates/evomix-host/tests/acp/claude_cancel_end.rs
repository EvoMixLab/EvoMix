//! What a cancelled turn leaves behind: the half answer, the order on the wire, the draft clear, and
//! a cancel that comes after the stop or while nothing runs.

use std::time::Duration;

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_cancel::{cancel_running, key_names, now_seconds, times_of, wait_for_keys};
use crate::claude_fake::ANSWER;
use crate::claude_session::{Session, open};
use crate::wire_frames::{response_index, session_update_indices, written_frames};

fn withdrawn(session: &Session) -> usize {
    session
        .updates()
        .iter()
        .filter(|update| update["_meta"]["evomix/withdrawn"] == true)
        .count()
}

/// Checks that every update of the turn was written before its response.
fn updates_came_before(session: &Session, id: &Value) -> TestResult {
    let frames = written_frames(&session.client)?;
    let response = response_index(&frames, id).ok_or("the response was never written")?;
    let late: Vec<usize> = session_update_indices(&frames)
        .into_iter()
        .filter(|index| *index > response)
        .collect();
    assert!(
        late.is_empty(),
        "updates written after the response: {late:?}"
    );
    Ok(())
}

/// Waits until the fake has recorded its end hook `name`.
async fn wait_for_hook(session: &Session, name: &str) -> TestResult {
    let deadline = tokio::time::Instant::now() + ANSWER;
    while !session
        .fake
        .events("hook")
        .iter()
        .any(|entry| entry["name"] == name)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the fake never posted {name}").into());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(())
}

#[tokio::test]
async fn the_half_answer_stands_and_its_last_update_is_written_before_the_response() -> TestResult {
    let session = open().await?;
    let (pending, _sent) = cancel_running(&session, "running until ctrl-c").await?;
    let id = pending.id();
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert_eq!(session.spoken(), "Half answer, then the rest.");
    assert_eq!(withdrawn(&session), 0, "{:?}", session.updates());
    updates_came_before(&session, &id)?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn the_draft_is_cleared_in_order_before_the_next_message_is_pasted() -> TestResult {
    let session = open().await?;
    let (pending, _sent) = cancel_running(&session, "running until ctrl-c").await?;
    let reply = pending.wait_within(ANSWER).await?;
    let answered = now_seconds();
    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");

    // Sent while the draft clear is still queued: the paste has to come after the clear keys.
    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");

    let order: Vec<String> = session
        .fake
        .recorded()
        .iter()
        .filter_map(|entry| match entry["event"].as_str()? {
            "key" => entry["name"].as_str().map(str::to_owned),
            "prompt" => Some(format!("prompt:{}", entry["text"].as_str()?)),
            _ => None,
        })
        .collect();
    let mut expected = vec![
        "prompt:running until ctrl-c".to_owned(),
        "ctrl-c".to_owned(),
    ];
    expected.extend(std::iter::repeat_n("ctrl-u".to_owned(), 12));
    expected.push("ctrl-k".to_owned());
    expected.push("prompt:hello".to_owned());
    assert_eq!(order, expected);

    // The clear waits 150 ms, presses Ctrl+U twelve times 50 ms apart, then Ctrl+K and waits 150 ms
    // more. The fake records a key when it reads it, which on a busy machine is later than when it
    // came, so the clear is timed as a whole from the response, which goes out as the clear starts.
    let hello = session
        .fake
        .events("prompt")
        .iter()
        .find(|entry| entry["text"] == "hello")
        .and_then(|entry| entry["t"].as_f64())
        .ok_or("the fake never took hello")?;
    let cleared = hello - answered;
    assert!(
        (0.7..5.0).contains(&cleared),
        "hello came {cleared:.3} s after the response"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn the_response_does_not_wait_for_the_draft_clear() -> TestResult {
    let session = open().await?;
    let (pending, _sent) = cancel_running(&session, "running until ctrl-c").await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert!(
        times_of(&session, "ctrl-k").is_empty(),
        "the clear was still running when the response came: {:?}",
        key_names(&session)
    );
    wait_for_keys(&session, "ctrl-k", 1).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_turn_stopped_before_anything_was_shown_is_answered_after_the_row_wait() -> TestResult {
    let session = open().await?;
    let (pending, sent) = cancel_running(&session, "running with nothing shown").await?;
    let reply = pending.wait_within(ANSWER).await?;
    let answered = now_seconds() - sent;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert_eq!(session.spoken(), "", "{:?}", session.updates());
    assert!(
        answered < 5.0,
        "the prompt ended {answered:.3} s after the cancel"
    );
    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancel_that_comes_after_the_stop_still_clears_the_draft() -> TestResult {
    let session = open().await?;
    let pending = session
        .client
        .start_call(
            "session/prompt",
            session.prompt_params("stop before answer"),
        )
        .await?;
    wait_for_hook(&session, "Interrupt").await?;
    session
        .client
        .send_notification("session/cancel", json!({"sessionId": session.id}))
        .await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    wait_for_keys(&session, "ctrl-k", 1).await?;
    assert_eq!(
        times_of(&session, "ctrl-u").len(),
        12,
        "{:?}",
        key_names(&session)
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancel_after_a_stop_hook_still_stops_a_turn_that_goes_on() -> TestResult {
    let session = open().await?;
    let pending = session
        .client
        .start_call("session/prompt", session.prompt_params("stop then goes on"))
        .await?;
    wait_for_hook(&session, "Stop").await?;
    session
        .client
        .send_notification("session/cancel", json!({"sessionId": session.id}))
        .await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    let keys = key_names(&session);
    assert_eq!(keys.first().map(String::as_str), Some("ctrl-c"), "{keys:?}");
    wait_for_keys(&session, "ctrl-k", 1).await?;
    assert_eq!(times_of(&session, "ctrl-u").len(), 12, "{keys:?}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancel_while_nothing_runs_presses_no_key() -> TestResult {
    let session = open().await?;
    let first = session.prompt("hello").await?;
    assert_eq!(first["result"]["stopReason"], "end_turn", "{first}");

    session
        .client
        .send_notification("session/cancel", json!({"sessionId": session.id}))
        .await?;
    let next = session.prompt("hello").await?;

    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    assert!(key_names(&session).is_empty(), "{:?}", key_names(&session));
    session.client.shutdown_and_join().await??;
    Ok(())
}
