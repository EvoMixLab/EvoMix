//! How a prompt turn ends, and which turns may run at the same time.

use std::sync::Arc;

use agent_client_protocol::v1::schema::ContentBlock;
use evomix_host::acp::turn::{map_turn_end, rewind_meta};
use evomix_host::acp::{DriverError, TurnEndSignal, TurnOutcome};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock_driver::{MockDriver, MockSessionRecord};
use crate::wire_frames::error_code;
use crate::wire_session::{WireSession, open_session, text_prompt};

#[tokio::test]
async fn prompt_stop_reasons_and_rewind_meta_match_wire_schema() -> TestResult {
    let driver = MockDriver::with_prompt(|_ctx, index, _blocks| {
        Box::pin(async move {
            match index {
                0 => Ok(TurnOutcome::end_turn()),
                1 => Ok(TurnOutcome::max_tokens()),
                2 => Ok(TurnOutcome::refusal()),
                3 => Ok(TurnOutcome::cancelled()),
                4 => Ok(TurnOutcome::cancelled().meta(rewind_meta())),
                _ => Ok(TurnOutcome::end_turn()),
            }
        })
    });
    let session = WireSession::start(driver).await?;

    let expected = [
        json!({"stopReason": "end_turn"}),
        json!({"stopReason": "max_tokens"}),
        json!({"stopReason": "refusal"}),
        json!({"stopReason": "cancelled"}),
        json!({"stopReason": "cancelled", "_meta": {"evomix/interrupted": "rewind"}}),
    ];
    for want in expected {
        let frame = session.prompt("go").await?;
        assert!(frame.get("error").is_none(), "turn must succeed: {frame}");
        assert_eq!(frame["result"], want);
    }
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver that holds the turn of the prompt "HOLD" until `release` turns true.
fn holding_driver(release: &watch::Receiver<bool>) -> Arc<MockDriver> {
    let release = release.clone();
    MockDriver::with_prompt(move |_ctx, _index, blocks| {
        let mut release = release.clone();
        let hold = blocks
            .iter()
            .any(|block| matches!(block, ContentBlock::Text(content) if content.text == "HOLD"));
        Box::pin(async move {
            if hold {
                while !*release.borrow() {
                    if release.changed().await.is_err() {
                        break;
                    }
                }
            }
            Ok(TurnOutcome::end_turn())
        })
    })
}

#[tokio::test]
async fn concurrent_prompt_same_session_31002_other_session_unaffected() -> TestResult {
    let (release_tx, release_rx) = watch::channel(false);
    let busy = WireSession::start(holding_driver(&release_rx)).await?;
    let idle_id = open_session(&busy.client).await?;

    let holder = busy.start_prompt("HOLD", 1).await?;
    let second = busy.prompt("second on A").await?;
    assert_eq!(error_code(&second), Some(-31002), "{second}");
    assert!(second.get("result").is_none());

    let on_idle = busy
        .client
        .call("session/prompt", text_prompt(&idle_id, "on B"))
        .await?;
    assert_eq!(on_idle["result"]["stopReason"], json!("end_turn"));

    release_tx.send(true)?;
    assert_eq!(
        holder.wait().await?["result"]["stopReason"],
        json!("end_turn")
    );

    let after_release = busy.prompt("after release").await?;
    assert_eq!(after_release["result"]["stopReason"], json!("end_turn"));
    busy.client.shutdown_and_join().await??;
    Ok(())
}

/// A driver whose turns end as the hook events of the session say.
fn hook_ended_driver() -> Arc<MockDriver> {
    MockDriver::with_prompt(|ctx, _index, _blocks| {
        Box::pin(async move {
            loop {
                let event = ctx
                    .record
                    .next_hook_event()
                    .await
                    .map_err(|_| DriverError::general("hook stream ended"))?;
                if let Some(signal) = TurnEndSignal::from_hook(&event) {
                    return map_turn_end(&signal, false);
                }
            }
        })
    })
}

async fn post_hook(record: &MockSessionRecord, event: &str, body: Value) -> TestResult<u16> {
    let reply = post_url(&record.hook_url(event)?, &body).await?;
    Ok(reply.status)
}

#[tokio::test]
async fn http_hook_events_drive_driver_turn_end_and_error_mapping() -> TestResult {
    let session = WireSession::start(hook_ended_driver()).await?;
    let record = &session.record;

    let stopped = session.start_prompt("one", 1).await?;
    let stop = json!({"session_id": session.id, "stop_hook_active": false, "last_assistant_message": "done"});
    assert_eq!(post_hook(record, "Stop", stop).await?, 200);
    assert_eq!(
        stopped.wait().await?["result"]["stopReason"],
        json!("end_turn")
    );

    let limited = session.start_prompt("two", 2).await?;
    let stop_failure = json!({"session_id": session.id, "error": "rate_limit", "error_details": "429 too many", "last_assistant_message": Value::Null});
    post_hook(record, "StopFailure", stop_failure).await?;
    let limited = limited.wait().await?;
    assert_eq!(error_code(&limited), Some(-31001));
    assert_eq!(limited["error"]["data"]["kind"], json!("rate_limit"));
    assert_eq!(limited["error"]["data"]["detail"], json!("429 too many"));

    // Claude Code sends the interrupt of a rejected permission with and without `via`.
    let interrupts = [
        json!({"session_id": session.id, "source": "system", "reason": "permission_denied", "via": "hook"}),
        json!({"session_id": session.id, "source": "system", "reason": "permission_denied"}),
    ];
    for (interrupt, prompts_so_far) in interrupts.into_iter().zip(3..) {
        let refused = session.start_prompt("refused", prompts_so_far).await?;
        post_hook(record, "Interrupt", interrupt).await?;
        assert_eq!(
            refused.wait().await?["result"]["stopReason"],
            json!("refusal")
        );
    }
    session.client.shutdown_and_join().await??;
    Ok(())
}
