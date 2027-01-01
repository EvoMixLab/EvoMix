//! Work that Claude Code starts itself: `_evomix/own_work`, and a cancel that stops it.

use std::time::Duration;

use serde_json::{Value, json};

use crate::TestResult;
use crate::claude_fake::{ANSWER, FakeClaude, call, config, new_session};
use crate::wire_frames::has_method;
use crate::wire_harness::WireClient;

const OWN_WORK: &str = "_evomix/own_work";

fn asking_for_own_work() -> Value {
    json!({"_meta": {"evomix/ownWork": true, "evomix/messageTaken": true}})
}

/// A session whose client asked for the notices of own work.
async fn open_asking(fake: &FakeClaude, capabilities: Value) -> TestResult<(WireClient, String)> {
    let client = WireClient::start_with(fake.driver(), config());
    client.initialize_with(json!(1), capabilities).await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();
    Ok((client, id))
}

async fn prompt(client: &WireClient, id: &str, text: &str) -> TestResult<Value> {
    call(
        client,
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": text}]}),
    )
    .await
}

/// Every notification of the session with `method`, in the order in which they reached the client.
fn notices(client: &WireClient, method: &str) -> Vec<Value> {
    client
        .notifications()
        .into_iter()
        .filter(|frame| has_method(frame, method))
        .collect()
}

/// Waits until `count` notices with `method` have reached the client, and returns them.
async fn wait_for(client: &WireClient, method: &str, count: usize) -> TestResult<Vec<Value>> {
    let deadline = tokio::time::Instant::now() + ANSWER;
    loop {
        let found = notices(client, method);
        if found.len() >= count {
            return Ok(found);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("only {} notices of {method}: {found:?}", found.len()).into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The session updates between the client and the session, as (method, text) pairs where a text is there.
fn wire_order(client: &WireClient) -> Vec<String> {
    client
        .notifications()
        .into_iter()
        .filter_map(|frame| {
            let method = frame.get("method")?.as_str()?.to_owned();
            if method != "session/update" && !method.starts_with("_evomix/") {
                return None;
            }
            let text = frame
                .pointer("/params/update/content/text")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Some(format!("{method} {text}").trim().to_owned())
        })
        .collect()
}

#[tokio::test]
async fn own_work_is_announced_before_its_updates_and_ends_after_them() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_asking(&fake, asking_for_own_work()).await?;

    let reply = prompt(&client, &id, "own work with hooks").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let ended = wait_for(&client, OWN_WORK, 2).await?;
    assert_eq!(
        ended[0]["params"],
        json!({"sessionId": id, "state": "started"}),
        "{ended:?}"
    );
    assert_eq!(
        ended[1]["params"],
        json!({"sessionId": id, "state": "ended", "stopReason": "end_turn"}),
        "{ended:?}"
    );

    let order = wire_order(&client);
    let position = |wanted: &str| order.iter().position(|entry| entry == wanted);
    let started = position(OWN_WORK);
    let own_text = position("session/update Own");
    let ended = order
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.as_str() == OWN_WORK)
        .map(|(index, _)| index)
        .nth(1);
    let (Some(started), Some(own_text), Some(ended)) = (started, own_text, ended) else {
        return Err(format!("the notices and the own text are not all there: {order:?}").into());
    };
    assert!(
        started < own_text && own_text < ended,
        "the work stands between its two notices: {order:?}"
    );
    let updates = client.session_updates(&id);
    let spoken: String = updates
        .iter()
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .filter_map(|update| update["content"]["text"].as_str())
        .collect();
    assert_eq!(spoken, "First answer.Own answer.");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn own_work_that_fails_ends_with_the_error_of_a_prompt() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_asking(&fake, asking_for_own_work()).await?;

    let reply = prompt(&client, &id, "own work fails").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let ended = wait_for(&client, OWN_WORK, 2).await?;
    assert_eq!(
        ended[1]["params"],
        json!({
            "sessionId": id,
            "state": "ended",
            "error": {
                "code": -31001,
                "message": "Model API error: rate_limit",
                "data": {"kind": "rate_limit", "detail": "API Error: Rate limit reached"}
            }
        }),
        "{ended:?}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_cancel_without_a_prompt_stops_the_work_that_claude_code_started() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_asking(&fake, asking_for_own_work()).await?;

    let reply = prompt(&client, &id, "own work until ctrl-c").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    fake.wait_recorded("own-work-running").await?;
    let deadline = tokio::time::Instant::now() + ANSWER;
    while !client
        .session_updates(&id)
        .iter()
        .any(|update| update["content"]["text"] == "Own half")
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("the own text never reached the client".into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    client
        .send_notification("session/cancel", json!({"sessionId": id}))
        .await?;
    let ended = wait_for(&client, OWN_WORK, 2).await?;
    assert_eq!(
        ended[1]["params"],
        json!({"sessionId": id, "state": "ended", "stopReason": "cancelled"}),
        "{ended:?}"
    );
    let keys: Vec<String> = fake
        .events("key")
        .iter()
        .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
        .filter(|name| name == "ctrl-c" || name == "esc")
        .collect();
    assert_eq!(keys, ["ctrl-c"], "the same key stops own work");

    client
        .send_notification("session/cancel", json!({"sessionId": id}))
        .await?;
    tokio::time::sleep(Duration::from_millis(80)).await;
    let after: Vec<String> = fake
        .events("key")
        .iter()
        .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
        .filter(|name| name == "ctrl-c" || name == "esc")
        .collect();
    assert_eq!(after, ["ctrl-c"], "nothing runs, so a cancel does nothing");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn own_work_that_ends_while_a_message_is_sent_ends_between_its_updates() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(
        fake.driver_with(&[("FAKE_CLAUDE_OWN_WORK_CLOSE", "1")]),
        config(),
    );
    client
        .initialize_with(json!(1), asking_for_own_work())
        .await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();

    let reply = prompt(&client, &id, "own work open").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    fake.wait_recorded("own-work-open").await?;
    let deadline = tokio::time::Instant::now() + ANSWER;
    while !client
        .session_updates(&id)
        .iter()
        .any(|update| update["content"]["text"] == "Own start.")
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("the own text never reached the client".into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let reply = prompt(&client, &id, "hello").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let ended = wait_for(&client, OWN_WORK, 2).await?;
    assert_eq!(
        ended[0]["params"],
        json!({"sessionId": id, "state": "started"}),
        "{ended:?}"
    );
    assert_eq!(
        ended[1]["params"],
        json!({"sessionId": id, "state": "ended", "stopReason": "end_turn"}),
        "{ended:?}"
    );
    let order = wire_order(&client);
    let position = |wanted: &str| order.iter().position(|entry| entry == wanted);
    let started = position(OWN_WORK);
    let own_answer = position("session/update Own answer.");
    let ended = order
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.as_str() == OWN_WORK)
        .map(|(index, _)| index)
        .nth(1);
    let (Some(started), Some(own_answer), Some(ended)) = (started, own_answer, ended) else {
        return Err(format!("the notices and the own text are not all there: {order:?}").into());
    };
    assert!(
        started < own_answer && own_answer < ended,
        "the own answer stands between the notices: {order:?}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_client_that_did_not_ask_sees_the_updates_but_no_notice() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_asking(&fake, json!({})).await?;

    let reply = prompt(&client, &id, "own work with hooks").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    fake.wait_recorded("own-work-done").await?;
    let deadline = tokio::time::Instant::now() + ANSWER;
    while !client
        .session_updates(&id)
        .iter()
        .any(|update| update["content"]["text"] == "answer.")
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("the own text never reached the client".into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        notices(&client, OWN_WORK).is_empty(),
        "own work was not asked for"
    );
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_late_display_of_own_work_that_ended_begins_no_own_work() -> TestResult {
    let fake = FakeClaude::new()?;
    let (client, id) = open_asking(&fake, asking_for_own_work()).await?;

    let reply = prompt(&client, &id, "own work with late display").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let ended = wait_for(&client, OWN_WORK, 2).await?;
    assert_eq!(
        ended[1]["params"],
        json!({"sessionId": id, "state": "ended", "stopReason": "end_turn"}),
        "{ended:?}"
    );
    fake.wait_recorded("own-work-late-done").await?;
    fake.release()?;
    fake.wait_recorded("late-display-sent").await?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        notices(&client, OWN_WORK).len(),
        2,
        "the late display begins no work: {:?}",
        notices(&client, OWN_WORK)
    );
    let spoken: String = client
        .session_updates(&id)
        .iter()
        .filter(|update| update["sessionUpdate"] == "agent_message_chunk")
        .filter_map(|update| update["content"]["text"].as_str())
        .collect();
    assert_eq!(spoken, "First answer.Own answer.");
    client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn own_work_that_begins_while_a_message_is_sent_starts_before_its_updates() -> TestResult {
    let fake = FakeClaude::new()?;
    let client = WireClient::start_with(
        fake.driver_with(&[
            ("FAKE_CLAUDE_DROP_KEYS", "1"),
            ("FAKE_CLAUDE_OWN_WORK_DISPLAY_ON_DROP", "1"),
        ]),
        config(),
    );
    client
        .initialize_with(json!(1), asking_for_own_work())
        .await?;
    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    let id = reply["result"]["sessionId"]
        .as_str()
        .ok_or("sessionId missing")?
        .to_owned();

    let reply = prompt(&client, &id, "hello").await?;
    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    let ended = wait_for(&client, OWN_WORK, 2).await?;
    assert_eq!(ended[0]["params"]["state"], "started", "{ended:?}");
    assert_eq!(ended[1]["params"]["state"], "ended", "{ended:?}");
    let order = wire_order(&client);
    let started = order.iter().position(|entry| entry == OWN_WORK);
    let own = order
        .iter()
        .position(|entry| entry == "session/update Own shown.");
    let ended = order
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.as_str() == OWN_WORK)
        .map(|(index, _)| index)
        .nth(1);
    let (Some(started), Some(own), Some(ended)) = (started, own, ended) else {
        return Err(format!("the notices and the own text are not all there: {order:?}").into());
    };
    assert!(
        started < own && own < ended,
        "the work stands between its two notices: {order:?}"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
