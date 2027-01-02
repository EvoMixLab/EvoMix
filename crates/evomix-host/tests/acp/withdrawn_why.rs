//! Why nobody waits for an answer any more. The client gets it with the cancel.

use std::time::Duration;

use evomix_host::acp::AcpServerConfig;
use serde_json::{Value, json};

use crate::TestResult;
use crate::cancel::driver_waiting_for_cancel;
use crate::http_client::post_url;
use crate::mock::eventually;
use crate::permission_hook::PostedHook;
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
        let reply = hook.reply().await?.json()?;
        let output = &reply["hookSpecificOutput"];
        let said = match what {
            "Elicitation" => &output["action"],
            _ => &output["decision"]["behavior"],
        };
        assert!(*said == "cancel" || *said == "deny", "{what}: {reply}");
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

/// Without a prompt, a cancel stops what Claude Code has begun itself.
#[tokio::test]
async fn a_cancel_of_its_own_work_ends_the_questions_of_claude_code() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    session.record.updates.own_work_started().await?;
    let (hook, request) = ask(&session, "Bash").await?;
    session.cancel().await?;
    eventually(|| session.record.cancel_count() == 1).await?;
    hook.hang_up();
    assert_eq!(why(&session, &request).await?, json!("over"));
    session.client.shutdown_and_join().await??;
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

#[tokio::test]
async fn a_question_ends_with_its_call() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let (hook, form) = ask(&session, "AskUserQuestion").await?;
    let body = json!({"session_id": "s", "tool_name": "AskUserQuestion", "tool_input": {},
        "tool_use_id": form["params"]["toolCallId"], "tool_response": "ok"});
    let url = session.record.hook_url("PostToolUse")?;
    assert_eq!(post_url(&url, &body).await?.status, 200);
    assert_eq!(hook.reply().await?.json()?, json!({}));
    assert_eq!(why(&session, &form).await?, json!("over"));
    session.client.shutdown_and_join().await??;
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
