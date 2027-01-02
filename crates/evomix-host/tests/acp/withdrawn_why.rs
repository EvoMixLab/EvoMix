//! Why nobody waits for an answer any more. The client gets it with the cancel.

use std::sync::atomic::Ordering;
use std::time::Duration;

use evomix_host::acp::{AcpServerConfig, TerminalAnswer};
use serde_json::{Value, json};

use crate::TestResult;
use crate::cancel::driver_waiting_for_cancel;
use crate::http_client::post_url;
use crate::mock::eventually;
use crate::mock_session::lock;
use crate::permission_hook::{PostedHook, denied};
use crate::server_forms::asked_by_a_server;
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

/// What Claude Code asks: for a permission, a question of its own, and the form of a server.
const ASKED: [&str; 3] = ["Bash", "AskUserQuestion", "Elicitation"];

async fn ask(session: &WireSession, what: &str) -> TestResult<(PostedHook, Value)> {
    let hook = match what {
        "Bash" => session.post_permission(what, json!({"command": "ls"}), json!([]))?,
        "AskUserQuestion" => {
            let options = json!([{"label": "Red"}]);
            let questions = json!({"questions": [{"question": "Which?", "options": options}]});
            session.post_permission(what, questions, json!([]))?
        }
        _ => {
            let url = session.record.hook_url(what)?;
            PostedHook::post(url, asked_by_a_server("form")?)
        }
    };
    let request = if what == "Bash" {
        session.client.next_permission_request().await?
    } else {
        session
            .client
            .agent_request("elicitation/create", 0)
            .await?
    };
    Ok((hook, request))
}

/// What the only cancel of this request says.
async fn why(session: &WireSession, request: &Value) -> TestResult<Value> {
    let id = &request["id"];
    eventually(|| session.client.cancels_of(id) > 0).await?;
    session.prompt("after").await?;
    assert_eq!(session.client.cancels_of(id), 1);
    Ok(session.client.why_cancelled(id).ok_or("no cancel")?)
}

/// Whether Claude Code reads in this reply that nobody has answered.
fn is_refused(reply: &Value) -> bool {
    let output = &reply["hookSpecificOutput"];
    output["action"] == json!("cancel") || output["decision"]["behavior"] == json!("deny")
}

/// Claude Code closes the connection when somebody has answered in its terminal, where a form of a server
/// never stands.
#[tokio::test]
async fn a_hook_that_hangs_up_has_been_answered_elsewhere() -> TestResult {
    for (what, expected) in ASKED.into_iter().zip(["elsewhere", "elsewhere", "over"]) {
        let session = WireSession::with_forms(fast_config()).await?;
        let (hook, request) = ask(&session, what).await?;
        hook.hang_up();
        assert_eq!(why(&session, &request).await?, json!(expected), "{what}");
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn the_end_of_a_turn_ends_all_its_questions() -> TestResult {
    let forms = json!({"elicitation": {"form": {}}});
    for what in ASKED {
        let driver = driver_waiting_for_cancel();
        let session = WireSession::with_capabilities(driver, fast_config(), forms.clone()).await?;
        let prompt = session.start_prompt("work", 1).await?;
        let (hook, request) = ask(&session, what).await?;
        session.cancel().await?;
        assert!(is_refused(&hook.reply().await?.json()?), "{what}");
        prompt.wait().await?;
        assert_eq!(why(&session, &request).await?, json!("over"), "{what}");
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

/// Claude Code stops everything then, and hangs up on the rest of what it asks.
#[tokio::test]
async fn a_refusal_that_stops_ends_the_other_questions() -> TestResult {
    for (refusal, expected) in [
        ("reject-and-stop", "over"),
        ("cancel", "over"),
        ("decline", "elsewhere"),
    ] {
        let session = WireSession::with_forms(fast_config()).await?;
        let (permission, asked) = ask(&session, "Bash").await?;
        let (question, form) = ask(&session, "AskUserQuestion").await?;
        let (refused, open, request) = if refusal == "reject-and-stop" {
            session.select_option(&asked, refusal).await?;
            (permission, question, form)
        } else {
            let answer = json!({ "action": refusal });
            session.client.respond(form["id"].clone(), answer).await?;
            (question, permission, asked)
        };
        refused.reply().await?;
        open.hang_up();
        assert_eq!(why(&session, &request).await?, json!(expected), "{refusal}");

        let (hook, later) = ask(&session, "Bash").await?;
        hook.hang_up();
        assert_eq!(why(&session, &later).await?, json!("elsewhere"));
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

/// It goes on in the background, so somebody can still answer it in the terminal.
#[tokio::test]
async fn a_refusal_that_stops_claude_does_not_end_the_question_of_a_subagent() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let body = json!({"session_id": "s", "agent_id": "a1", "agent_type": "Explore", "tool_name": "Bash",
        "tool_input": {"command": "pwd"}});
    let of_subagent = PostedHook::post(session.record.hook_url("PermissionRequest")?, body);
    let request = session.client.next_permission_request().await?;
    let (refused, asked) = ask(&session, "Bash").await?;
    session.select_option(&asked, "reject-and-stop").await?;
    refused.reply().await?;
    of_subagent.hang_up();
    assert_eq!(why(&session, &request).await?, json!("elsewhere"));
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// Without a prompt, a cancel stops what Claude Code has begun itself. Until it has stopped, nobody is asked.
#[tokio::test]
async fn a_cancel_of_its_own_work_ends_the_questions_of_claude_code() -> TestResult {
    for what in ASKED {
        let session = WireSession::with_forms(fast_config()).await?;
        *lock(&session.record.cancel_delay) = Duration::from_secs(1);
        session.record.updates.own_work_started().await?;
        let (hook, request) = ask(&session, what).await?;
        session.cancel().await?;
        assert!(is_refused(&hook.reply().await?.json()?), "{what}");
        let late = session.post_permission("Bash", json!({"command": "pwd"}), json!([]))?;
        assert_eq!(late.decision().await?, denied("Cancelled by user"));
        let mut in_terminal = session.record.terminal_questions.ask().await?;
        let answer = tokio::time::timeout(Duration::from_millis(500), in_terminal.answer());
        assert_eq!(answer.await?, TerminalAnswer::Cancelled);
        let has_stopped = session.record.cancel_finished.load(Ordering::SeqCst) > 0;
        assert!(!has_stopped, "too slow to be sure of anything");

        assert_eq!(why(&session, &request).await?, json!("over"), "{what}");
        let (_hook, later) = ask(&session, "Bash").await?;
        let input = &later["params"]["toolCall"]["rawInput"];
        assert_eq!(*input, json!({"command": "ls"}), "{what}");
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn the_end_of_a_session_ends_all_its_questions() -> TestResult {
    for what in ASKED {
        let session = WireSession::with_forms(fast_config()).await?;
        let (_hook, request) = ask(&session, what).await?;
        let close = json!({"sessionId": session.id});
        session.client.call("session/close", close).await?;
        assert_eq!(why(&session, &request).await?, json!("over"), "{what}");
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

/// What the result of a question is without an answer. Claude Code goes on with the second one if the person has
/// set a time limit in its settings.
fn without_an_answer() -> [(Value, &'static str); 2] {
    let too_late = json!({"questions": [], "answers": {}, "afkTimeoutMs": 60000});
    [(json!("ok"), "over"), (too_late, "expired")]
}

#[tokio::test]
async fn a_question_ends_with_its_call() -> TestResult {
    for (response, expected) in without_an_answer() {
        let session = WireSession::with_forms(fast_config()).await?;
        let (hook, form) = ask(&session, "AskUserQuestion").await?;
        let body = json!({"session_id": "s", "tool_name": "AskUserQuestion", "tool_input": {},
            "tool_use_id": form["params"]["toolCallId"], "tool_response": response});
        let url = session.record.hook_url("PostToolUse")?;
        assert_eq!(post_url(&url, &body).await?.status, 200);
        assert_eq!(hook.reply().await?.json()?, json!({}));
        assert_eq!(why(&session, &form).await?, json!(expected));
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn a_question_of_a_subagent_ends_with_its_call() -> TestResult {
    for (response, expected) in without_an_answer() {
        let session = WireSession::with_forms(fast_config()).await?;
        let body = json!({"session_id": "s", "agent_id": "a1", "agent_type": "Explore", "tool_use_id": "t1",
            "tool_name": "AskUserQuestion", "tool_response": response,
            "tool_input": {"questions": [{"question": "Which?", "options": [{"label": "Red"}]}]}});
        let url = |event: &str| session.record.hook_url(event);
        post_url(&url("PreToolUse")?, &body).await?;
        let hook = PostedHook::post(url("PermissionRequest")?, body.clone());
        let form = session
            .client
            .agent_request("elicitation/create", 0)
            .await?;
        post_url(&url("PostToolUse")?, &body).await?;
        assert_eq!(hook.reply().await?.json()?, json!({}));
        assert_eq!(why(&session, &form).await?, json!(expected));
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

#[tokio::test]
async fn a_question_expires_if_the_server_has_a_limit() -> TestResult {
    for what in ASKED {
        let config = AcpServerConfig {
            approval_expiry: Duration::from_millis(50),
            ..fast_config()
        };
        let session = WireSession::with_forms(config).await?;
        let (hook, request) = ask(&session, what).await?;
        assert_eq!(hook.reply().await?.status, 200);
        assert_eq!(why(&session, &request).await?, json!("expired"), "{what}");
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}
