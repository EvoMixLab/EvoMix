//! The keys that stop a running Claude Code turn: which key goes out when, how far apart, and the
//! fallback that ends Claude Code when no stop comes.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::TestResult;
use crate::claude_fake::{ANSWER, FakeClaude, error_message, gone_within};
use crate::claude_session::{Session, open};
use crate::wire_frames::error_code;
use crate::wire_harness::PendingResponse;

/// The only keys a cancel may send: Ctrl+C, Esc, and the draft clear's Ctrl+U and Ctrl+K.
const CANCEL_KEYS: [&str; 4] = ["ctrl-c", "esc", "ctrl-u", "ctrl-k"];

pub(crate) fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs_f64())
        .unwrap_or_default()
}

/// The keys the fake received, in order, with the time each one came.
fn keys(session: &Session) -> Vec<(String, f64)> {
    session
        .fake
        .events("key")
        .iter()
        .filter_map(|entry| Some((entry["name"].as_str()?.to_owned(), entry["t"].as_f64()?)))
        .collect()
}

pub(crate) fn key_names(session: &Session) -> Vec<String> {
    keys(session).into_iter().map(|(name, _)| name).collect()
}

/// The keys that stop the turn, without the draft clear that follows them.
fn stop_keys(session: &Session) -> Vec<String> {
    key_names(session)
        .into_iter()
        .filter(|name| name == "ctrl-c" || name == "esc")
        .collect()
}

pub(crate) fn times_of(session: &Session, name: &str) -> Vec<f64> {
    keys(session)
        .into_iter()
        .filter(|(key, _)| key == name)
        .map(|(_, at)| at)
        .collect()
}

/// When the `nth` key called `name` came, counting from 0.
pub(crate) fn key_at(session: &Session, name: &str, nth: usize) -> TestResult<f64> {
    times_of(session, name).get(nth).copied().ok_or_else(|| {
        format!(
            "key {name} number {} never came: {:?}",
            nth + 1,
            key_names(session)
        )
        .into()
    })
}

/// Waits until the fake has received `count` keys called `name`.
pub(crate) async fn wait_for_keys(session: &Session, name: &str, count: usize) -> TestResult {
    let deadline = tokio::time::Instant::now() + ANSWER;
    while times_of(session, name).len() < count {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "the fake never received {count} {name}: {:?}",
                key_names(session)
            )
            .into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok(())
}

/// Waits until the fake has taken a prompt with `text`.
async fn wait_for_prompt(fake: &FakeClaude, text: &str) -> TestResult {
    let deadline = tokio::time::Instant::now() + ANSWER;
    while !fake
        .events("prompt")
        .iter()
        .any(|entry| entry["text"] == text)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the fake never took the prompt {text:?}").into());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(())
}

/// Starts a prompt, waits until the fake has taken it, then sends the cancel. Returns the pending
/// prompt and when the cancel was sent.
pub(crate) async fn cancel_running(
    session: &Session,
    text: &str,
) -> TestResult<(PendingResponse, f64)> {
    let pending = session
        .client
        .start_call("session/prompt", session.prompt_params(text))
        .await?;
    wait_for_prompt(&session.fake, text).await?;
    let sent = now_seconds();
    session
        .client
        .send_notification("session/cancel", json!({"sessionId": session.id}))
        .await?;
    Ok((pending, sent))
}

fn assert_only_cancel_keys(session: &Session) {
    for name in key_names(session) {
        assert!(
            CANCEL_KEYS.contains(&name.as_str()),
            "unexpected key {name}: {:?}",
            key_names(session)
        );
    }
}

#[tokio::test]
async fn ctrl_c_is_pressed_at_once_and_it_alone_stops_the_turn() -> TestResult {
    let session = open().await?;
    let (pending, sent) = cancel_running(&session, "running until ctrl-c").await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    let pressed = key_at(&session, "ctrl-c", 0)?;
    assert!(
        pressed - sent < 1.0,
        "Ctrl+C came {:.3} s after the cancel",
        pressed - sent
    );
    assert_eq!(stop_keys(&session), ["ctrl-c"], "{:?}", key_names(&session));
    assert_only_cancel_keys(&session);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn esc_stops_a_turn_that_ignores_ctrl_c_half_a_second_after_ctrl_c() -> TestResult {
    let session = open().await?;
    let (pending, _sent) = cancel_running(&session, "running until esc").await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    let first = key_at(&session, "ctrl-c", 0)?;
    let escape = key_at(&session, "esc", 0)?;
    let gap = escape - first;
    assert!(
        (0.3..1.5).contains(&gap),
        "Esc came {gap:.3} s after Ctrl+C"
    );
    assert_eq!(
        stop_keys(&session),
        ["ctrl-c", "esc"],
        "{:?}",
        key_names(&session)
    );
    assert_only_cancel_keys(&session);
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn esc_is_ignored_until_the_second_ctrl_c_which_comes_two_seconds_after_the_first()
-> TestResult {
    let session = open().await?;
    let (pending, _sent) = cancel_running(&session, "running until second ctrl-c").await?;
    let reply = pending.wait_within(ANSWER).await?;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    let first = key_at(&session, "ctrl-c", 0)?;
    let escape = key_at(&session, "esc", 0)?;
    let second = key_at(&session, "ctrl-c", 1)?;
    assert!(
        second - first >= 1.5,
        "two Ctrl+C came {:.3} s apart, but never within 1.5 s",
        second - first
    );
    assert!(
        second - first < 4.0,
        "Ctrl+C came {:.3} s after the first",
        second - first
    );
    assert!(
        first < escape && escape < second,
        "{:?}",
        key_names(&session)
    );
    assert_eq!(
        stop_keys(&session),
        ["ctrl-c", "esc", "ctrl-c"],
        "{:?}",
        key_names(&session)
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_turn_that_never_stops_is_ended_three_seconds_after_the_first_key() -> TestResult {
    let session = open().await?;
    let pid = session.fake.pid()?;
    let (pending, sent) = cancel_running(&session, "running forever").await?;
    let reply = pending.wait_within(ANSWER).await?;
    let answered = now_seconds() - sent;

    assert_eq!(reply["result"]["stopReason"], "cancelled", "{reply}");
    assert!(
        answered >= 2.5,
        "the prompt ended {answered:.3} s after the cancel"
    );
    // Well before the ACP cancel backstop (10 s): a turn end lost here would be answered there.
    assert!(
        answered < 6.0,
        "the prompt ended {answered:.3} s after the cancel"
    );
    assert_eq!(
        key_names(&session),
        ["ctrl-c", "esc", "ctrl-c"],
        "{:?}",
        key_names(&session)
    );
    assert!(
        gone_within(pid, Duration::from_secs(10)).await?,
        "Claude Code still runs"
    );

    let later = session.prompt("hello").await?;
    assert_eq!(error_code(&later), Some(-32002), "{later}");
    assert!(
        error_message(&later).contains("Claude Code has ended"),
        "{later}"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}
