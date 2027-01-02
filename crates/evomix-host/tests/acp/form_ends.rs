//! A form of an MCP server ends with the call behind it. Claude Code does not hang up if the server gives up, or if
//! the time for the call is over, and it only says which server has asked.

use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::permission_hook::PostedHook;
use crate::server_forms::{FORM, asked_by_a_server, replied};
use crate::wire_harness::fast_config;
use crate::wire_session::WireSession;

/// What Claude Code says when a call takes long.
const GOES_ON: &str = "MCP tool \"x/create\" is still running after 120s. It was moved to the background as task k1 and keeps running";

/// A hook and its body. `a/1` is a call of the subagent `a`.
type Said = (&'static str, Value);

fn said(event: &'static str, call: &str, server: &str) -> Said {
    let mut body = json!({"session_id": "s", "prompt_id": "p1", "cwd": "/tmp", "tool_name": "mcp__x__create",
        "tool_input": {"call": call}, "tool_use_id": call, "tool_response": "x", "error": "x", "reason": "x",
        "source": "x", "mcp_server": {"name": server, "source": "dynamic"}});
    if let Some((agent, _)) = call.split_once('/') {
        body["agent_id"] = json!(agent);
        body["agent_type"] = json!("Explore");
    }
    (event, body)
}

fn begins(call: &str) -> Said {
    said("PreToolUse", call, "reports")
}

fn returns(call: &str) -> Said {
    said("PostToolUse", call, "reports")
}

fn goes_to_the_background(call: &str) -> Said {
    let (event, mut body) = returns(call);
    body["tool_response"] = json!([{"type": "text", "text": GOES_ON}]);
    (event, body)
}

/// The end of a turn, while these agents, and calls of these servers, go on in the background.
fn stops(agent: &str, agents: &[&str], servers: &[&str]) -> Said {
    let event = if agent.is_empty() {
        "Stop"
    } else {
        "SubagentStop"
    };
    let agents = agents
        .iter()
        .map(|agent| json!({"id": agent, "type": "subagent"}));
    let servers = servers
        .iter()
        .map(|server| json!({"id": "k1", "type": "MCP task", "server": server}));
    // What a server reports, without a call of Claude.
    let news = json!({"id": "m1", "type": "monitor", "server": "reports"});
    let (event, mut body) = said(event, agent, "");
    body["background_tasks"] = agents
        .chain(servers)
        .chain([json!({"id": "b1", "type": "shell"}), news])
        .collect();
    (event, body)
}

async fn say(session: &WireSession, hooks: &[Said]) -> TestResult {
    for (event, body) in hooks {
        let url = session.record.hook_url(event)?;
        assert_eq!(post_url(&url, body).await?.status, 200, "{event}");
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

/// What runs when the form comes, what does not end it, and what does.
async fn ends(before: &[Said], meanwhile: &[Said], end: Said) -> TestResult {
    let case = format!("{before:?} {meanwhile:?} {end:?}");
    let session = WireSession::with_forms(fast_config()).await?;
    say(&session, before).await?;
    let (hook, form) = ask(&session).await?;
    say(&session, meanwhile).await?;
    assert_eq!(withdrawn(&session, &form).await?, 0, "{case}");
    say(&session, &[end]).await?;
    // With an empty reply, Claude Code would open a dialog for a call that is over.
    assert_eq!(hook.reply().await?.json()?, replied("cancel"), "{case}");
    assert_eq!(withdrawn(&session, &form).await?, 1, "{case}");
    assert_eq!(
        session.client.why_cancelled(&form["id"]),
        Some(json!("over"))
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_form_ends_with_the_last_call_that_could_have_asked() -> TestResult {
    let one = || vec![begins("1")];
    for event in [
        "PostToolUse",
        "PostToolUseFailure",
        "PermissionDenied",
        "Stop",
        "StopFailure",
        "Interrupt",
    ] {
        let call = if event.contains("Tool") || event == "PermissionDenied" {
            "1"
        } else {
            ""
        };
        ends(&one(), &[], said(event, call, "reports")).await?;
    }
    ends(&[begins("1"), begins("2")], &[returns("1")], returns("2")).await?;
    ends(&one(), &[begins("2")], returns("1")).await?;
    let another = ["PreToolUse", "PostToolUse"].map(|event| said(event, "2", "other"));
    let [begin_another, end_another] = another;
    ends(&[begins("1"), begin_another], &[end_another], returns("1")).await
}

#[tokio::test]
async fn a_form_of_a_subagent_ends_with_its_call_or_with_the_subagent() -> TestResult {
    let call = || vec![begins("a/1")];
    let others = [stops("", &["a"], &[]), stops("b/", &["a"], &[])];
    ends(&call(), &others, returns("a/1")).await?;
    ends(&call(), &[], stops("a/", &[], &[])).await?;
    // No hook says that a subagent was stopped. Then it is missing at the end of the next turn of Claude.
    ends(&call(), &others, stops("", &[], &[])).await?;
    // A subagent that fails does not end the calls of Claude.
    ends(
        &[begins("1")],
        &[said("StopFailure", "a/", "")],
        returns("1"),
    )
    .await
}

/// A call that takes long goes on in the background, and has returned for Claude. `Stop` names its server until the
/// call has really ended.
#[tokio::test]
async fn a_form_of_a_call_in_the_background_ends_after_it() -> TestResult {
    let moved = || vec![begins("1"), goes_to_the_background("1")];
    let meanwhile = [begins("2"), returns("2"), stops("", &[], &["reports"])];
    ends(&moved(), &meanwhile, stops("", &[], &["other"])).await?;
    let both = [moved(), vec![begins("2")]].concat();
    ends(&both, &[returns("2")], stops("", &[], &[])).await?;
    // EvoMix has not seen the call, because it is older than this start of Claude Code.
    let older = [stops("", &[], &["reports"])];
    ends(&older, &[], stops("", &[], &[])).await
}

/// Nothing says then when the form is over.
#[tokio::test]
async fn a_form_without_a_call_waits_for_its_answer() -> TestResult {
    let session = WireSession::with_forms(fast_config()).await?;
    let (hook, form) = ask(&session).await?;
    say(&session, &[begins("1"), returns("1"), stops("", &[], &[])]).await?;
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
    for refused in ["1", "a/1"] {
        let session = WireSession::with_forms(fast_config()).await?;
        say(&session, &[begins(refused), begins("2")]).await?;
        let url = session.record.hook_url("PermissionRequest")?;
        let permission = PostedHook::post(url, begins(refused).1);
        let request = session.client.next_permission_request().await?;
        assert_eq!(request["params"]["toolCall"]["toolCallId"], json!(refused));
        session.select_option(&request, "reject-once").await?;
        permission.reply().await?;
        let (hook, _form) = ask(&session).await?;
        say(&session, &[returns("2")]).await?;
        assert_eq!(hook.reply().await?.json()?, replied("cancel"), "{refused}");
        session.client.shutdown_and_join().await??;
    }
    Ok(())
}
