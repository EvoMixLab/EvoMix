//! When a turn is over: at its last row in the transcript, and what happens when the row does not
//! come or cannot be read.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::TestResult;
use crate::claude_session::{Session, error_kind, error_message, open, open_with};
use crate::wire_frames::error_code;

fn chunks(session: &Session) -> Vec<Value> {
    session
        .updates()
        .into_iter()
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .collect()
}

fn withdrawn(session: &Session) -> usize {
    chunks(session)
        .iter()
        .filter(|chunk| chunk["_meta"]["evomix/withdrawn"] == true)
        .count()
}

#[tokio::test]
async fn a_turn_ends_at_its_last_row_so_the_answer_is_not_taken_back() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "Hello from the fake.");
    assert_eq!(withdrawn(&session), 0, "{:?}", chunks(&session));
    assert_eq!(chunks(&session).len(), 2, "{:?}", chunks(&session));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_stopped_turn_ends_at_its_harness_row() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("stop after answer").await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert_eq!(session.spoken(), "Almost done.");
    assert_eq!(withdrawn(&session), 0, "{:?}", chunks(&session));
    assert_eq!(chunks(&session).len(), 1, "{:?}", chunks(&session));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_turn_stopped_before_anything_was_shown_is_answered_without_its_row() -> TestResult {
    let session = open().await?;

    let started = Instant::now();
    let reply = session.prompt("stop before answer").await?;
    let elapsed = started.elapsed();

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert!(
        elapsed < Duration::from_secs(5),
        "answered half a second after the Interrupt, not after {elapsed:?}"
    );
    assert!(chunks(&session).is_empty(), "{:?}", chunks(&session));
    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_late_answer_of_a_stopped_turn_does_not_count_for_the_next_turn() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("stop then late answer").await?;
    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");

    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    assert_eq!(session.spoken(), "Hello from the fake.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_late_thought_and_tool_call_of_a_stopped_turn_do_not_count_for_the_next_turn()
-> TestResult {
    let session = open().await?;

    let reply = session.prompt("stop then late thought").await?;
    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");

    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    assert_eq!(session.spoken(), "Hello from the fake.");
    let updates = session.updates();
    assert!(
        !updates
            .iter()
            .any(|update| update["sessionUpdate"] == "agent_thought_chunk"),
        "the late thought is not shown: {updates:?}"
    );
    assert!(
        !updates
            .iter()
            .any(|update| update["sessionUpdate"] == "tool_call"),
        "the late tool call is not shown: {updates:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_late_row_of_a_stopped_turn_that_comes_while_nothing_runs_counts_for_nothing()
-> TestResult {
    let session = open().await?;

    let reply = session.prompt("stop then late thought later").await?;
    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    session.fake.wait_recorded("late-row-written").await?;
    tokio::time::sleep(Duration::from_millis(300)).await;

    let updates = session.updates();
    assert!(
        !updates
            .iter()
            .any(|update| update["sessionUpdate"] == "agent_thought_chunk"),
        "the late thought is not shown: {updates:?}"
    );
    assert!(
        !updates
            .iter()
            .any(|update| update["sessionUpdate"] == "tool_call"),
        "the late tool call is not shown: {updates:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn work_claude_code_starts_itself_is_shown_and_a_row_after_its_end_is_not() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("own work soon").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    session.fake.wait_recorded("own-work-written").await?;
    session
        .wait_until(Duration::from_secs(5), |session| {
            session.spoken().contains("Own answer.")
        })
        .await?;

    let updates = session.updates();
    let thoughts: Vec<&str> = updates
        .iter()
        .filter(|update| update["sessionUpdate"] == "agent_thought_chunk")
        .filter_map(|update| update["content"]["text"].as_str())
        .collect();
    assert_eq!(thoughts, ["An own thought."], "{updates:?}");
    let calls: Vec<&Value> = updates
        .iter()
        .filter(|update| update["sessionUpdate"] == "tool_call")
        .collect();
    assert_eq!(calls.len(), 1, "{updates:?}");
    assert_eq!(calls[0]["toolCallId"], "toolu_own");
    let done: Vec<&Value> = updates
        .iter()
        .filter(|update| {
            update["sessionUpdate"] == "tool_call_update" && update["status"] == "completed"
        })
        .collect();
    assert_eq!(done.len(), 1, "{updates:?}");
    assert_eq!(session.spoken(), "Hello from the fake.Own answer.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn work_claude_code_starts_itself_that_is_still_open_is_shown_while_a_message_is_sent()
-> TestResult {
    let session = open_with(&[("FAKE_CLAUDE_OWN_WORK_CLOSE", "1")]).await?;

    let first = session.prompt("own work open").await?;
    assert_eq!(first["result"]["stopReason"], "end_turn", "{first}");
    session.fake.wait_recorded("own-work-open").await?;
    session
        .wait_until(Duration::from_secs(5), |session| {
            session.spoken().contains("Own start.")
        })
        .await?;

    let second = session.prompt("hello").await?;

    assert_eq!(second["result"]["stopReason"], "end_turn", "{second}");
    assert_eq!(
        session.spoken(),
        "Opened.Own start.Own answer.Hello from the fake."
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_row_of_the_message_before_its_stop_hook_keeps_the_text_of_other_work_open() -> TestResult
{
    let session = open().await?;

    let first = session.prompt("own work open").await?;
    assert_eq!(first["result"]["stopReason"], "end_turn", "{first}");
    session.fake.wait_recorded("own-work-open").await?;
    session
        .wait_until(Duration::from_secs(5), |session| {
            session.spoken().contains("Own start.")
        })
        .await?;

    let second = session.prompt("row before stop").await?;

    assert_eq!(second["result"]["stopReason"], "end_turn", "{second}");
    assert_eq!(session.spoken(), "Opened.Own start.Row first.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_turn_with_an_unreadable_line_keeps_its_shown_message() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("unreadable line").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "Shown answer.");
    assert_eq!(withdrawn(&session), 0, "{:?}", chunks(&session));
    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_turn_that_is_not_saved_fails_after_state_done_and_the_session_goes_on() -> TestResult {
    let session = open().await?;

    let started = Instant::now();
    let reply = session.prompt("cannot save").await?;
    let elapsed = started.elapsed();

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("not_saved"), "{reply}");
    assert!(
        elapsed >= Duration::from_secs(4) && elapsed < Duration::from_secs(12),
        "five seconds after state=done, not after {elapsed:?}"
    );
    let detail = reply["error"]["data"]["detail"]
        .as_str()
        .unwrap_or_default();
    assert!(detail.contains("transcript"), "{detail}");
    assert!(detail.contains(".jsonl"), "{detail}");
    assert_eq!(session.spoken(), "Shown but not saved.");
    assert_eq!(withdrawn(&session), 0, "{:?}", chunks(&session));

    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_transcript_that_cannot_be_read_fails_the_prompt_and_every_later_one() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("transcript unreadable").await?;

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("transcript_unreadable"), "{reply}");
    assert!(
        error_message(&reply).contains("Close the session and open it again"),
        "{reply}"
    );
    let later = session.prompt("hello").await?;
    assert_eq!(error_code(&later), Some(-31000), "{later}");
    assert_eq!(error_kind(&later), Some("transcript_unreadable"), "{later}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn after_an_error_a_shown_message_that_begins_with_the_answer_stays() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("error in second block").await?;

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("server_error"), "{reply}");
    assert_eq!(session.spoken(), "line 0\nline 1\nline 2\nline 0\n");
    assert_eq!(withdrawn(&session), 0, "{:?}", chunks(&session));
    assert!(
        chunks(&session)
            .iter()
            .all(|chunk| chunk["messageId"] == "display-block-1"),
        "{:?}",
        chunks(&session)
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_state_done_of_the_turn_before_does_not_count_for_the_next_turn() -> TestResult {
    let session = open().await?;

    let first = session.prompt("late done").await?;
    assert_eq!(first["result"]["stopReason"], "end_turn", "{first}");

    // The done report of the first turn arrives after the second turn began, and the second
    // turn runs longer than five seconds: it must still end at its last row.
    let second = session.prompt("slow answer").await?;
    assert_eq!(second["result"]["stopReason"], "end_turn", "{second}");
    assert_eq!(session.spoken(), "Done but late.Slow answer.");
    session.client.shutdown_and_join().await??;
    Ok(())
}
