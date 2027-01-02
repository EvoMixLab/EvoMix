//! What an MCP server of Claude Code asks a person. It comes through a hook of its own.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::{BoxFuture, DriverError};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::permission_hook::PostedHook;
use crate::wire_frames::{has_method, written_frames};
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

pub(crate) const FORM: &str = "elicitation/create";

/// Its fields are not in the order of the alphabet, and no float has its number.
const FIELDS: &str = r#"{"type":"object","properties":{"width":{"type":"integer","maximum":9007199254740993},"height":{"type":"integer"}},"required":["width"]}"#;

/// The body that Claude Code posts when a server wants to know something.
pub(crate) fn asked_by_a_server(mode: &str) -> TestResult<Value> {
    let mut body = json!({"session_id": "s", "hook_event_name": "Elicitation", "cwd": "/tmp",
        "mcp_server_name": "reports", "message": "How big?", "mode": mode});
    match mode {
        "url" => body["url"] = json!("https://example.com/sign-in"),
        _ => body["requested_schema"] = serde_json::from_str(FIELDS)?,
    }
    Ok(body)
}

fn post(session: &WireSession, body: Value) -> TestResult<PostedHook> {
    let url = session.record.hook_url("Elicitation")?;
    Ok(PostedHook::post(url, body))
}

/// What Claude Code gets.
pub(crate) fn replied(action: &str) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": "Elicitation", "action": action}})
}

#[tokio::test]
async fn a_form_of_a_server_reaches_the_client_as_it_is() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let hook = post(&session, asked_by_a_server("form")?)?;
    let form = session.client.agent_request(FORM, 0).await?;
    let fields: Value = serde_json::from_str(FIELDS)?;
    let expected = json!({
        "sessionId": session.id,
        "message": "How big?",
        "_meta": {"evomix/mcpServer": {"name": "reports"}},
        "mode": "form",
        "requestedSchema": fields,
    });
    // As texts, because the order of the fields counts, and every digit.
    assert_eq!(form["params"].to_string(), expected.to_string());

    let content: Value = serde_json::from_str(r#"{"width":9007199254740993,"height":null}"#)?;
    let answer = json!({"action": "accept", "content": content});
    session.client.respond(form["id"].clone(), answer).await?;
    let mut expected = replied("accept");
    expected["hookSpecificOutput"]["content"] = content;
    let reply = hook.reply().await?.json()?;
    assert_eq!(reply.to_string(), expected.to_string());
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_page_of_a_server_has_its_address_and_a_name() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let mut named = asked_by_a_server("url")?;
    named["elicitation_id"] = json!("e1");
    for (known, body) in [named, asked_by_a_server("url")?].into_iter().enumerate() {
        let hook = post(&session, body)?;
        let page = session.client.agent_request(FORM, known).await?;
        let params = &page["params"];
        assert_eq!(params["mode"], json!("url"));
        assert_eq!(params["url"], json!("https://example.com/sign-in"));
        let name = params["elicitationId"].as_str().ok_or("no name")?;
        assert!(if known == 0 {
            name == "e1"
        } else {
            !name.is_empty()
        });

        let answer = json!({"action": "accept", "content": {"a": 1}});
        session.client.respond(page["id"].clone(), answer).await?;
        assert_eq!(hook.reply().await?.json()?, replied("accept"));
    }
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_server_learns_that_nobody_has_filled_in_its_form() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let cases = [
        (json!({"action": "decline"}), "decline"),
        (json!({"action": "cancel"}), "cancel"),
        (json!({"action": "later"}), "cancel"),
        (json!(1), "cancel"),
    ];
    let count = cases.len();
    for (known, (answer, action)) in cases.into_iter().enumerate() {
        let hook = post(&session, asked_by_a_server("form")?)?;
        let form = session.client.agent_request(FORM, known).await?;
        session.client.respond(form["id"].clone(), answer).await?;
        assert_eq!(hook.reply().await?.json()?, replied(action));
    }
    let hook = post(&session, asked_by_a_server("form")?)?;
    let form = session.client.agent_request(FORM, count).await?;
    session
        .client
        .respond_error(form["id"].clone(), -32601, "unknown")
        .await?;
    assert_eq!(hook.reply().await?.json()?, replied("cancel"));
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// After an empty reply, Claude Code asks in its terminal.
#[tokio::test]
async fn what_the_client_cannot_show_stays_in_the_terminal() -> TestResult {
    for (elicitation, mode) in [
        (Value::Null, "form"),
        (Value::Null, "url"),
        (json!({"url": {}}), "form"),
        (json!({"form": {}}), "url"),
        (json!({"form": {}, "url": {}}), "later"),
    ] {
        let name = format!("{elicitation} {mode}");
        let capabilities = json!({ "elicitation": elicitation });
        let session =
            WireSession::with_capabilities(MockDriver::new(), fast_config(), capabilities).await?;
        let hook = post(&session, asked_by_a_server(mode)?)?;
        assert_eq!(hook.reply().await?.json()?, json!({}), "{name}");
        assert!(session.client.agent_requests(FORM).is_empty(), "{name}");
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

/// Only the question is left to the terminal. The session goes on, although it has lost a hook.
#[tokio::test]
async fn what_nobody_can_read_stays_in_the_terminal_too() -> TestResult {
    let mut without_message = asked_by_a_server("form")?;
    without_message["message"] = Value::Null;
    let mut without_fields = asked_by_a_server("form")?;
    without_fields["requested_schema"] = Value::Null;
    for elicitation in [Value::Null, json!({"form": {}})] {
        let capabilities = json!({ "elicitation": elicitation });
        let session =
            WireSession::with_capabilities(MockDriver::new(), fast_config(), capabilities).await?;
        for body in [&without_message, &without_fields] {
            let reply = post(&session, body.clone())?.reply().await?;
            assert_eq!((reply.status, reply.json()?), (200, json!({})), "{body}");
        }
        assert!(session.client.agent_requests(FORM).is_empty());
        let prompt = session.prompt("go on").await?;
        assert_eq!(prompt["result"]["stopReason"], json!("end_turn"));
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

/// Posts the hook in a task of its own, and gives a form that does not wait the time to overtake the answer.
fn ask_during_create(
    record: Arc<MockSessionRecord>,
) -> BoxFuture<'static, Result<(), DriverError>> {
    Box::pin(async move {
        if let (Ok(url), Ok(body)) = (record.hook_url("Elicitation"), asked_by_a_server("form")) {
            let _hook = PostedHook::post(url, body);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    })
}

/// What is still on its way to the client comes first.
#[tokio::test]
async fn a_form_does_not_overtake_what_was_sent_before_it() -> TestResult {
    let driver = MockDriver::new();
    driver.on_create(ask_during_create);
    let capabilities = json!({"elicitation": {"form": {}}});
    let session = WireSession::with_capabilities(driver, fast_config(), capabilities).await?;
    session.client.agent_request(FORM, 0).await?;
    let frames = written_frames(&session.client)?;
    let position = |is_it: &dyn Fn(&Value) -> bool| frames.iter().position(is_it);
    let opened = position(&|frame| frame["result"]["sessionId"] == json!(session.id));
    let asked = position(&|frame| has_method(frame, FORM));
    assert!(opened.is_some() && opened < asked, "{frames:?}");
    session.client.shutdown_and_join().await??;
    Ok(())
}
