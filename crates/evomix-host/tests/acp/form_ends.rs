//! A form of an MCP server ends with the call behind it. Claude Code does not hang up if the server gives up, or if
//! the time for the call is over, and it only says which server has asked.

use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::permission_hook::PostedHook;
use crate::server_forms::{FORM, asked_by_a_server, replied};
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

/// What a hook says: its event, the call, and the server. `a/1` is a call of the subagent `a`.
type Said = [&'static str; 3];

const TURN_ENDS: Said = ["Stop", "", ""];

fn begins(call: &'static str) -> Said {
    ["PreToolUse", call, "reports"]
}

fn returns(call: &'static str) -> Said {
    ["PostToolUse", call, "reports"]
}

fn body([_, call, server]: Said) -> Value {
    let mut body = json!({"session_id": "s", "prompt_id": "p1", "cwd": "/tmp", "tool_name": "mcp__x__create",
        "tool_input": {"call": call}, "tool_use_id": call, "tool_response": "x", "error": "x"});
    if !server.is_empty() {
        body["mcp_server"] = json!({"name": server, "source": "dynamic"});
    }
    if let Some((agent, _)) = call.split_once('/') {
        body["agent_id"] = json!(agent);
        body["agent_type"] = json!("Explore");
    }
    body
}

async fn say(session: &WireSession, hooks: &[Said]) -> TestResult {
    for said in hooks {
        let url = session.record.hook_url(said[0])?;
        assert_eq!(post_url(&url, &body(*said)).await?.status, 200, "{said:?}");
    }
    Ok(())
}

async fn ask(session: &WireSession) -> TestResult<(PostedHook, Value)> {
    let url = session.record.hook_url("Elicitation")?;
    let hook = PostedHook::post(url, asked_by_a_server("form")?);
    let form = session.client.agent_request(FORM, 0).await?;
    Ok((hook, form))
}

/// How often the client was told that nobody waits for this form any more.
async fn withdrawn(session: &WireSession, form: &Value) -> TestResult<usize> {
    session.prompt("go on").await?;
    Ok(session.client.cancels_of(&form["id"]))
}

#[tokio::test]
async fn a_form_ends_with_the_last_call_that_could_have_asked() -> TestResult {
    let of_another = ["PreToolUse", "2", "other"];
    let another_returns = ["PostToolUse", "2", "other"];
    // What runs when the form comes, what does not end it, and what does.
    let cases: [(&[Said], &[Said], Said); 8] = [
        (&[begins("1")], &[], returns("1")),
        (&[begins("1")], &[], ["PostToolUseFailure", "1", "reports"]),
        (&[begins("1"), begins("2")], &[returns("1")], returns("2")),
        (&[begins("1")], &[begins("2")], returns("1")),
        (&[begins("1"), of_another], &[another_returns], returns("1")),
        (&[begins("a/1")], &[TURN_ENDS], returns("a/1")),
        (&[begins("a/1")], &[], ["SubagentStop", "a/", ""]),
        (&[begins("1")], &[], TURN_ENDS),
    ];
    for (before, meanwhile, end) in cases {
        let session = WireSession::with_forms(fast_config()).await?;
        say(&session, before).await?;
        let (hook, form) = ask(&session).await?;
        say(&session, meanwhile).await?;
        assert_eq!(withdrawn(&session, &form).await?, 0, "{before:?} {end:?}");
        say(&session, &[end]).await?;
        // With an empty reply, Claude Code would open a dialog for a call that is over.
        assert_eq!(hook.reply().await?.json()?, replied("cancel"), "{end:?}");
        assert_eq!(withdrawn(&session, &form).await?, 1, "{before:?} {end:?}");
        let why = session.client.why_cancelled(&form["id"]);
        assert_eq!(why, Some(json!("over")));
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}

/// A call that takes long goes on in the background, and has returned for Claude. Nothing says when it really ends.
#[tokio::test]
async fn a_form_of_a_call_in_the_background_stays() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    say(&session, &[begins("1"), returns("1")]).await?;
    let (hook, form) = ask(&session).await?;
    say(&session, &[begins("2"), returns("2"), TURN_ENDS]).await?;
    assert_eq!(withdrawn(&session, &form).await?, 0);
    let answer = json!({"action": "decline"});
    session.client.respond(form["id"].clone(), answer).await?;
    assert_eq!(hook.reply().await?.json()?, replied("decline"));
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// No hook says that a refused call is over.
#[tokio::test]
async fn a_refused_call_does_not_hold_a_form() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    say(&session, &[begins("1"), begins("2")]).await?;
    let url = session.record.hook_url("PermissionRequest")?;
    let permission = PostedHook::post(url, body(begins("1")));
    let request = session.client.next_permission_request().await?;
    assert_eq!(request["params"]["toolCall"]["toolCallId"], json!("1"));
    session.select_option(&request, "reject-once").await?;
    permission.reply().await?;
    let (hook, _form) = ask(&session).await?;
    say(&session, &[returns("2")]).await?;
    assert_eq!(hook.reply().await?.json()?, replied("cancel"));
    session.client.shutdown_and_join().await??;
    Ok(())
}
