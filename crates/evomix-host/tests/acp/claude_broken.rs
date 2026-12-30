//! An answer that breaks off: what Claude Code shows and keeps, and what the driver makes of it.

use std::time::Duration;

use serde_json::Value;

use crate::TestResult;
use crate::claude_fake::ANSWER;
use crate::claude_session::{Session, error_kind, error_message, open};
use crate::wire_frames::error_code;

fn chunks(session: &Session) -> Vec<Value> {
    session
        .updates()
        .into_iter()
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .collect()
}

fn text_of(chunk: &Value) -> &str {
    chunk["content"]["text"].as_str().unwrap_or_default()
}

fn is_withdrawn(chunk: &Value) -> bool {
    chunk["_meta"]["evomix/withdrawn"] == true
}

fn id_of(chunk: &Value) -> &str {
    chunk["messageId"].as_str().unwrap_or_default()
}

/// The text of each message in the order it first showed, and whether Claude Code took it back.
fn messages(session: &Session) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    for chunk in chunks(session) {
        let id = id_of(&chunk).to_owned();
        match out.iter_mut().find(|(seen, _, _)| *seen == id) {
            Some((_, text, withdrawn)) => {
                text.push_str(text_of(&chunk));
                *withdrawn |= is_withdrawn(&chunk);
            }
            None => out.push((id, text_of(&chunk).to_owned(), is_withdrawn(&chunk))),
        }
    }
    out
}

#[tokio::test]
async fn an_answer_that_breaks_and_is_asked_again_is_shown_once() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("cut answer").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let chunks = chunks(&session);
    assert!(
        chunks.iter().all(|chunk| chunk["messageId"].is_string()),
        "every chunk names its message: {chunks:?}"
    );
    assert_eq!(
        messages(&session),
        [
            (
                "display-cut-1".to_owned(),
                "line 1\nline 2\n".to_owned(),
                true
            ),
            (
                "display-cut-2".to_owned(),
                "line 1\nline 2\nline 3\nline 4\n".to_owned(),
                false
            ),
        ]
    );
    let withdrawn: Vec<&Value> = chunks.iter().filter(|chunk| is_withdrawn(chunk)).collect();
    assert_eq!(withdrawn.len(), 1, "{chunks:?}");
    assert_eq!(text_of(withdrawn[0]), "");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_answer_retried_without_streaming_comes_from_the_transcript_as_its_own_message()
-> TestResult {
    let session = open().await?;

    let reply = session.prompt("error answer").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let chunks = chunks(&session);
    assert_eq!(
        messages(&session),
        [
            (
                "display-error-1".to_owned(),
                "line 1\nline 2\n".to_owned(),
                true
            ),
            (
                "msg_whole".to_owned(),
                "line 1\nline 2\nline 3\nline 4\n".to_owned(),
                false
            ),
        ]
    );
    let withdrawn: Vec<&Value> = chunks.iter().filter(|chunk| is_withdrawn(chunk)).collect();
    assert_eq!(withdrawn.len(), 1, "{chunks:?}");
    assert_eq!(text_of(withdrawn[0]), "");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_answer_that_breaks_after_a_complete_block_stays_and_the_turn_fails() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("think break").await?;

    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("server_error"), "{reply}");
    assert_eq!(
        error_message(&reply),
        "Model API error: server_error",
        "{reply}"
    );
    assert_eq!(
        reply["error"]["data"]["detail"], "Connection lost mid-response",
        "{reply}"
    );
    assert_eq!(
        session.texts("agent_thought_chunk"),
        ["A thought before the break."]
    );
    assert_eq!(session.spoken(), "line 1\nline 2\n");
    let chunks = chunks(&session);
    assert!(
        chunks.iter().all(|chunk| !is_withdrawn(chunk)),
        "{chunks:?}"
    );
    assert!(
        chunks
            .iter()
            .all(|chunk| id_of(chunk) == "display-thinkbreak-1")
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_answer_only_in_the_transcript_goes_out_after_a_second_in_the_turn() -> TestResult {
    let session = open().await?;
    let pending = session
        .client
        .start_call("session/prompt", session.prompt_params("late answer"))
        .await?;
    session
        .wait_until(Duration::from_secs(10), |session| {
            !session.texts("agent_message_chunk").is_empty()
        })
        .await?;
    let chunks = chunks(&session);
    assert_eq!(id_of(&chunks[0]), "msg_late_1");
    assert_eq!(text_of(&chunks[0]), "An answer only in the transcript.");
    let stopped = session
        .fake
        .events("hook")
        .iter()
        .any(|hook| hook["name"] == "Stop");
    assert!(!stopped, "the answer went out before the turn ended");
    session.fake.release()?;

    let reply = pending.wait_within(ANSWER).await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "An answer only in the transcript.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn batches_of_an_answer_already_sent_are_ignored() -> TestResult {
    let session = open().await?;
    let pending = session
        .client
        .start_call("session/prompt", session.prompt_params("late display"))
        .await?;
    session
        .wait_until(Duration::from_secs(10), |session| {
            !session.texts("agent_message_chunk").is_empty()
        })
        .await?;
    let first = chunks(&session);
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(id_of(&first[0]), "msg_latedisplay_1");
    session.fake.release()?;

    let reply = pending.wait_within(ANSWER).await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let after = chunks(&session);
    assert_eq!(
        after.len(),
        1,
        "the batch that came after the answer is ignored: {after:?}"
    );
    assert_eq!(session.spoken(), "The answer from the transcript.");
    session.client.shutdown_and_join().await??;
    Ok(())
}
