//! Sending messages to Claude Code through ACP, and what streams back.

use std::time::Duration;

use serde_json::Value;

use crate::TestResult;
use crate::claude_fake::{ANSWER, error_message};
use crate::claude_session::open;
use crate::wire_frames::error_code;

#[tokio::test]
async fn a_prompt_is_written_as_one_paste_and_answered() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let prompts = session.fake.events("prompt");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["text"], "hello");
    assert_eq!(
        prompts[0]["send"], "ctrl-x-cr",
        "the prompt ends with Ctrl+X Enter"
    );
    assert_eq!(
        session.texts("agent_message_chunk"),
        ["Hello ", "from the fake."]
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_prompt_sent_right_after_session_new_is_answered() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.fake.events("prompt")[0]["send"], "ctrl-x-cr");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn the_text_of_a_turn_is_shown_once_byte_for_byte() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("hello").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    // The shown text and the transcript block have no id in common; they pair by order.
    assert_eq!(session.spoken(), "Hello from the fake.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_multi_line_prompt_reaches_claude_unchanged() -> TestResult {
    let session = open().await?;

    session.prompt("first line\nsecond line\n\nlast").await?;

    assert_eq!(
        session.fake.events("prompt")[0]["text"],
        "first line\nsecond line\n\nlast"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn batches_that_arrive_out_of_order_are_shown_in_order() -> TestResult {
    let session = open().await?;

    session.prompt("out of order").await?;

    assert_eq!(session.spoken(), "first second");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn text_streams_before_the_turn_ends() -> TestResult {
    let session = open().await?;

    let pending = session
        .client
        .start_call("session/prompt", session.prompt_params("slowly"))
        .await?;
    session
        .wait_until(Duration::from_secs(10), |session| {
            !session.texts("agent_message_chunk").is_empty()
        })
        .await?;
    assert_eq!(session.texts("agent_message_chunk"), ["Part one. "]);
    let stopped = session
        .fake
        .events("hook")
        .iter()
        .any(|hook| hook["name"] == "Stop");
    assert!(!stopped, "the first text arrived before the turn ended");
    session.fake.release()?;

    let reply = pending.wait_within(ANSWER).await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    assert_eq!(session.spoken(), "Part one. Part two.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn thinking_is_streamed_from_the_transcript() -> TestResult {
    let session = open().await?;

    session.prompt("think").await?;

    assert_eq!(session.texts("agent_thought_chunk"), ["Let me think."]);
    assert_eq!(session.spoken(), "The answer is 42.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_lost_display_batch_is_filled_in_from_the_transcript() -> TestResult {
    let session = open().await?;

    session.prompt("lose a batch").await?;

    assert_eq!(
        session.texts("agent_message_chunk"),
        ["Kept ", "lost text."]
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_tool_reported_by_hooks_is_shown_once() -> TestResult {
    let session = open().await?;

    session.prompt("use a tool").await?;

    let calls: Vec<Value> = session
        .updates()
        .into_iter()
        .filter(|update| update["sessionUpdate"] == "tool_call")
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["toolCallId"], "toolu_1");
    assert_eq!(calls[0]["title"], "/tmp/read-me.txt");
    assert_eq!(calls[0]["kind"], "read");
    assert_eq!(calls[0]["status"], "pending");
    let done: Vec<Value> = session
        .updates()
        .into_iter()
        .filter(|update| {
            update["sessionUpdate"] == "tool_call_update" && update["status"] == "completed"
        })
        .collect();
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0]["toolCallId"], "toolu_1");
    assert_eq!(done[0]["content"][0]["content"]["text"], "the file text");
    assert_eq!(session.spoken(), "Done.");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_tool_only_in_the_transcript_is_shown() -> TestResult {
    let session = open().await?;

    session.prompt("use a server tool").await?;

    let call = session
        .updates()
        .into_iter()
        .find(|update| update["sessionUpdate"] == "tool_call")
        .ok_or("no tool_call")?;
    assert_eq!(call["toolCallId"], "srvu_1");
    assert_eq!(call["title"], "web_search");
    let done = session
        .updates()
        .into_iter()
        .find(|update| update["sessionUpdate"] == "tool_call_update")
        .ok_or("no tool_call_update")?;
    assert_eq!(done["status"], "completed", "{done}");
    assert_eq!(done["content"][0]["content"]["text"], "result text");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_call_refused_before_it_runs_is_pending_then_failed_once() -> TestResult {
    let session = open().await?;

    session.prompt("refuse a tool").await?;

    let calls: Vec<Value> = session
        .updates()
        .into_iter()
        .filter(|update| update["sessionUpdate"] == "tool_call")
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["toolCallId"], "toolu_refused");
    assert_eq!(calls[0]["status"], "pending");
    let updates: Vec<Value> = session
        .updates()
        .into_iter()
        .filter(|update| update["sessionUpdate"] == "tool_call_update")
        .collect();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0]["toolCallId"], "toolu_refused");
    assert_eq!(updates[0]["status"], "failed");
    assert_eq!(
        updates[0]["content"][0]["content"]["text"],
        "Permission rule denied Bash"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_call_refused_in_the_transcript_is_pending_then_failed_once() -> TestResult {
    let session = open().await?;

    session.prompt("refuse in transcript").await?;

    let calls: Vec<Value> = session
        .updates()
        .into_iter()
        .filter(|update| update["sessionUpdate"] == "tool_call")
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["toolCallId"], "toolu_rejected");
    assert_eq!(calls[0]["status"], "pending");
    let updates: Vec<Value> = session
        .updates()
        .into_iter()
        .filter(|update| update["sessionUpdate"] == "tool_call_update")
        .collect();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0]["toolCallId"], "toolu_rejected");
    assert_eq!(updates[0]["status"], "failed");
    let text = updates[0]["content"][0]["content"]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(text.contains("InputValidationError"), "{text}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_rate_limit_failure_is_reported_and_the_session_goes_on() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("rate limit").await?;

    assert_eq!(error_code(&reply), Some(-31001), "{reply}");
    assert_eq!(reply["error"]["data"]["kind"], "rate_limit", "{reply}");
    assert_eq!(
        reply["error"]["data"]["detail"], "API Error: Rate limit reached",
        "{reply}"
    );
    let next = session.prompt("hello").await?;
    assert_eq!(next["result"]["stopReason"], "end_turn", "{next}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_authentication_failure_tells_the_person_to_sign_in() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("auth failure").await?;

    assert_eq!(error_code(&reply), Some(-32000), "{reply}");
    assert_eq!(
        reply["error"]["data"]["kind"], "authentication_failed",
        "{reply}"
    );
    let message = error_message(&reply);
    assert!(message.contains("sign in"), "{message}");
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn max_tokens_keeps_the_text_and_appends_the_missing_tail() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("max tokens").await?;

    assert_eq!(reply["result"]["stopReason"], "max_tokens", "{reply}");
    assert_eq!(session.spoken(), "Partial answer");
    session.client.shutdown_and_join().await??;
    Ok(())
}
