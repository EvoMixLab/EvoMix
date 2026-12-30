//! `session/close`, and the end of the connection.

use std::time::Duration;

use evomix_host::acp::{AcpServerConfig, DriverError, TurnOutcome};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::wire_frames::{error_code, error_session_id};
use crate::wire_harness::{WireClient, fast_config};
use crate::wire_session::{WireSession, open_session};

fn hook_port(record: &MockSessionRecord) -> TestResult<u16> {
    let url = record.hook_url("Stop")?;
    let rest = url
        .strip_prefix("http://127.0.0.1:")
        .ok_or("non loopback hook url")?;
    let port = rest
        .split('/')
        .next()
        .and_then(|port| port.parse::<u16>().ok())
        .ok_or("missing hook port")?;
    Ok(port)
}

async fn close(client: &WireClient, session_id: &str) -> TestResult<Value> {
    client
        .call("session/close", json!({"sessionId": session_id}))
        .await
}

async fn assert_session_is_gone(record: &MockSessionRecord, port: u16) {
    assert_eq!(record.close_count(), 1);
    assert!(
        !record.settings_exists(),
        "settings file removed on session/close"
    );
    assert!(
        !record.settings_dir_exists(),
        "settings temp dir removed on session/close"
    );
    assert_hook_listener_stopped(port).await;
}

async fn assert_hook_listener_stopped(port: u16) {
    let stopped_by = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .is_ok()
    {
        assert!(
            tokio::time::Instant::now() < stopped_by,
            "hook listener stopped"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn session_close_is_idempotent_and_cleans_everything_up() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let port = hook_port(&session.record)?;
    assert!(session.record.settings_exists());

    let first = close(&session.client, &session.id).await?;
    assert_eq!(first["result"], json!({}));
    assert_session_is_gone(&session.record, port).await;

    let second = close(&session.client, &session.id).await?;
    assert_eq!(second["result"], json!({}));
    assert_eq!(
        session.record.close_count(),
        1,
        "driver close must not run twice for repeated session/close"
    );

    let unknown = close(&session.client, "never-existed").await?;
    assert_eq!(unknown["result"], json!({}));

    let without_session_id = session.client.call("session/close", json!({})).await?;
    assert_eq!(error_code(&without_session_id), Some(-32602));

    let prompt_after_close = session.prompt("hi").await?;
    assert_eq!(error_code(&prompt_after_close), Some(-32002));
    assert_eq!(
        error_session_id(&prompt_after_close),
        Some(session.id.as_str())
    );

    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn session_close_during_prompt_cancels_turn_and_eof_closes_all_sessions() -> TestResult {
    let driver = MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            let mut cancel_rx = ctx.cancel_rx.clone();
            let mut close_rx = ctx.close_rx.clone();
            tokio::select! {
                _ = cancel_rx.changed() => {},
                _ = close_rx.changed() => {},
            }
            Ok(TurnOutcome::cancelled())
        })
    });
    let first = WireSession::start(driver.clone()).await?;
    let second_id = open_session(&first.client).await?;
    let second = driver.find_record(&second_id).ok_or("second record")?;

    let prompt = first.start_prompt("long", 1).await?;
    let close_reply = close(&first.client, &first.id).await?;
    assert_eq!(close_reply["result"], json!({}));
    let prompt_reply = prompt.wait_within(Duration::from_secs(2)).await?;
    assert_eq!(prompt_reply["result"]["stopReason"], json!("cancelled"));
    assert!(!first.record.settings_exists());
    assert!(first.record.close_count() >= 1);

    let served = first.client.shutdown_and_join().await?;
    assert!(served.is_ok(), "serve returns Ok on clean EOF: {served:?}");
    assert!(
        second.close_count() >= 1,
        "EOF closes remaining driver session"
    );
    assert!(!second.settings_exists(), "EOF removes settings file");
    assert!(
        !second.settings_dir_exists(),
        "EOF removes settings temp dir"
    );
    Ok(())
}

fn assert_close_failed(frame: &Value, detail_part: &str) {
    assert_eq!(error_code(frame), Some(-31000), "{frame}");
    assert_eq!(
        frame.pointer("/error/data/kind"),
        Some(&json!("close_failed")),
        "{frame}"
    );
    let detail = frame
        .pointer("/error/data/detail")
        .and_then(Value::as_str)
        .unwrap_or_default();
    assert!(
        detail.contains(detail_part),
        "the close failure names its cause: {frame}"
    );
}

#[tokio::test]
async fn a_driver_that_fails_to_close_reports_close_failed_and_still_closes() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    let port = hook_port(&session.record)?;
    session
        .record
        .fail_close(DriverError::general("claude did not stop in time"));

    let failed = close(&session.client, &session.id).await?;
    assert_close_failed(&failed, "claude did not stop in time");
    assert_session_is_gone(&session.record, port).await;

    let second = close(&session.client, &session.id).await?;
    assert_eq!(second["result"], json!({}));
    assert_eq!(
        session.record.close_count(),
        1,
        "a failed close is not retried"
    );

    let prompt_after_close = session.prompt("hi").await?;
    assert_eq!(error_code(&prompt_after_close), Some(-32002));
    session.client.shutdown_and_join().await??;
    Ok(())
}

#[tokio::test]
async fn a_driver_that_never_answers_close_is_reported_as_close_failed() -> TestResult {
    let config = AcpServerConfig {
        close_deadline: Duration::from_millis(200),
        ..fast_config()
    };
    let session = WireSession::start_with(MockDriver::new(), config).await?;
    let port = hook_port(&session.record)?;
    let _release = session.record.hold_close();

    let failed = close(&session.client, &session.id).await?;
    assert_close_failed(&failed, "did not answer");
    assert_session_is_gone(&session.record, port).await;

    let second = close(&session.client, &session.id).await?;
    assert_eq!(second["result"], json!({}));
    session.client.shutdown_and_join().await??;
    Ok(())
}
