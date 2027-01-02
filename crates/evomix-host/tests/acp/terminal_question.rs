//! A question that stands only in the terminal: the client sees a permission request whose only choice is `stop`.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::{TerminalAnswer, TurnOutcome};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::eventually;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::wire_frames::written_frames;
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

/// A driver whose prompt asks one question, keeps the answer, and ends the turn.
fn driver_asking_in_prompt(
    answers: Arc<std::sync::Mutex<Option<TerminalAnswer>>>,
) -> Arc<MockDriver> {
    MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let answers = answers.clone();
        Box::pin(async move {
            let mut question = ctx.record.terminal_questions.ask().await?;
            *lock(&answers) = Some(question.answer().await);
            Ok(TurnOutcome::end_turn())
        })
    })
}

#[tokio::test]
async fn a_question_is_a_permission_that_stands_for_itself() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    let call_id = &request["params"]["toolCall"]["toolCallId"];
    assert!(
        call_id.as_str().is_some_and(|id| id.starts_with("call_")),
        "{request}"
    );
    assert_eq!(request["params"]["toolCall"]["kind"], json!("other"));
    assert_eq!(
        request["params"]["toolCall"]["title"],
        json!("Claude Code asks something in its terminal")
    );
    assert_eq!(
        request["params"]["options"],
        json!([{"optionId": "stop", "name": "Stop", "kind": "reject_once"}])
    );
    assert_eq!(
        request["params"]["_meta"]["evomix/terminalQuestion"],
        json!(true)
    );
    let frames = written_frames(&session.client)?;
    assert!(
        frames
            .iter()
            .all(|frame| frame.pointer("/params/update/toolCallId") != Some(call_id)),
        "no tool_call is sent for a question"
    );

    session.select_option(&request, "stop").await?;
    assert_eq!(question.answer().await, TerminalAnswer::Stop);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_choice_that_was_not_offered_leaves_the_question_unanswered() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    session.select_option(&request, "allow-once").await?;
    let answer = question.answer().await;
    assert!(
        matches!(&answer, TerminalAnswer::Unanswered(reason) if !reason.is_empty()),
        "{answer:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_error_of_the_client_leaves_the_question_unanswered_with_its_reason() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    session
        .client
        .respond_error(request["id"].clone(), -32000, "the terminal is busy")
        .await?;
    let answer = question.answer().await;
    assert!(
        matches!(&answer, TerminalAnswer::Unanswered(reason) if reason.contains("the terminal is busy")),
        "{answer:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_client_cancel_answers_cancelled() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});
    session
        .client
        .respond(request["id"].clone(), cancelled)
        .await?;
    assert_eq!(question.answer().await, TerminalAnswer::Cancelled);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn withdrawing_sends_one_cancel_request() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    question.withdraw();
    eventually(|| session.client.cancels_of(&request["id"]) == 1).await?;
    // The round trip orders the count after anything else the withdrawal could still send.
    session.prompt("after").await?;
    assert_eq!(session.client.cancels_of(&request["id"]), 1);
    let why = session.client.why_cancelled(&request["id"]);
    assert_eq!(why, Some(json!("elsewhere")));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn dropping_an_unanswered_question_withdraws_it_once() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    drop(question);
    eventually(|| session.client.cancels_of(&request["id"]) == 1).await?;
    session.prompt("after").await?;
    assert_eq!(session.client.cancels_of(&request["id"]), 1);
    let why = session.client.why_cancelled(&request["id"]);
    assert_eq!(why, Some(json!("over")));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_question_answered_before_it_is_dropped_is_not_withdrawn() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    session.select_option(&request, "stop").await?;
    assert_eq!(question.answer().await, TerminalAnswer::Stop);
    drop(question);
    session.prompt("after").await?;
    assert_eq!(session.client.cancels_of(&request["id"]), 0);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn an_answer_wait_dropped_by_a_select_keeps_the_question_open() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    tokio::select! {
        biased;
        _ = question.answer() => return Err("the question was answered before the client chose".into()),
        () = std::future::ready(()) => {}
    }
    session.select_option(&request, "stop").await?;
    assert_eq!(question.answer().await, TerminalAnswer::Stop);
    session.prompt("after").await?;
    assert_eq!(session.client.cancels_of(&request["id"]), 0);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn session_cancel_withdraws_the_question_of_the_prompt_and_answers_cancelled() -> TestResult {
    let answers = Arc::new(std::sync::Mutex::new(None));
    let session = WireSession::start(driver_asking_in_prompt(answers.clone())).await?;
    let pending = session.start_prompt("ask", 1).await?;
    let request = session.client.next_permission_request().await?;
    session.cancel().await?;
    let reply: Value = pending.wait().await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"), "{reply}");
    assert_eq!(*lock(&answers), Some(TerminalAnswer::Cancelled));
    // The notification is written before the prompt's reply, so the count is final once the reply is here.
    assert_eq!(session.client.cancels_of(&request["id"]), 1);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn asking_on_a_closed_session_fails_and_sends_nothing() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    let asked = session.record.terminal_questions.ask().await;
    assert!(asked.is_err(), "a closed session asks nothing");
    assert!(
        session
            .client
            .agent_requests("session/request_permission")
            .is_empty()
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn the_question_is_sent_after_the_updates_before_it() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let input = json!({"command": "ls"});
    session
        .record
        .tools
        .record_pre_tool("s-question", "toolu_before", "Bash", &input)
        .await;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    let frames = written_frames(&session.client)?;
    let update = frames.iter().position(|frame| {
        frame.pointer("/params/update/toolCallId") == Some(&json!("toolu_before"))
    });
    let asked = frames
        .iter()
        .position(|frame| frame["method"] == json!("session/request_permission"));
    assert!(
        matches!((update, asked), (Some(update), Some(asked)) if update < asked),
        "{frames:?}"
    );
    session.select_option(&request, "stop").await?;
    assert_eq!(question.answer().await, TerminalAnswer::Stop);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_question_has_no_time_limit() -> TestResult {
    let mut config = fast_config();
    config.approval_expiry = Duration::from_millis(20);
    let session = WireSession::start_with(MockDriver::new(), config).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let request = session.client.next_permission_request().await?;
    // Well past the expiry that other permission requests have; the question still stands.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(session.client.cancels_of(&request["id"]), 0);
    session.select_option(&request, "stop").await?;
    assert_eq!(question.answer().await, TerminalAnswer::Stop);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_question_asked_during_a_prompt_gets_the_clients_answer() -> TestResult {
    let answers = Arc::new(std::sync::Mutex::new(None));
    let session = WireSession::start(driver_asking_in_prompt(answers.clone())).await?;
    let pending = session.start_prompt("ask", 1).await?;
    let request = session.client.next_permission_request().await?;
    session.select_option(&request, "stop").await?;
    let reply: Value = pending.wait().await?;
    assert_eq!(reply["result"]["stopReason"], json!("end_turn"), "{reply}");
    assert_eq!(*lock(&answers), Some(TerminalAnswer::Stop));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_question_asked_while_a_cancel_is_on_its_way_never_reaches_the_client() -> TestResult {
    let answers = Arc::new(std::sync::Mutex::new(None));
    let kept = answers.clone();
    let driver = MockDriver::with_prompt(move |ctx, _index, _blocks| {
        let kept = kept.clone();
        Box::pin(async move {
            let mut cancel_rx = ctx.cancel_rx.clone();
            let _ = cancel_rx.changed().await;
            let mut question = ctx.record.terminal_questions.ask().await?;
            *lock(&kept) = Some(question.answer().await);
            Ok(TurnOutcome::cancelled())
        })
    });
    let session = WireSession::start(driver).await?;
    let pending = session.start_prompt("ask", 1).await?;
    session.cancel().await?;
    pending.wait().await?;
    assert_eq!(*lock(&answers), Some(TerminalAnswer::Cancelled));
    let frames = written_frames(&session.client)?;
    assert!(
        !frames
            .iter()
            .any(|frame| frame["method"] == json!("session/request_permission")),
        "{frames:?}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn closing_the_session_cancels_an_open_question() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let _request = session.client.next_permission_request().await?;
    session
        .client
        .call("session/close", json!({"sessionId": session.id}))
        .await?;
    assert_eq!(question.answer().await, TerminalAnswer::Cancelled);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_lost_connection_cancels_an_open_question() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let mut question = session.record.terminal_questions.ask().await?;
    let _request = session.client.next_permission_request().await?;
    session.client.close_write().await?;
    assert_eq!(question.answer().await, TerminalAnswer::Cancelled);
    session.client.join_server().await??;
    Ok(())
}
