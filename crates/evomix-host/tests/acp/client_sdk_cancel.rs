//! The official SDK client cancels a session while its user has not answered a permission request.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    CancelNotification, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, StopReason,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, Client, ConnectTo, Error as AcpError};
use evomix_host::acp::{DriverError, DriverErrorKind, TurnOutcome};
use serde_json::json;
use tokio::sync::Notify;

use crate::TestResult;
use crate::client_sdk::{
    HookReply, open_session, read_hook_url, recorded_decision, serve, text_prompt,
};
use crate::http_client::post_url;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;
use crate::permission_hook::denied;

/// A driver whose turn fails when it is cancelled, once its permission hook has been answered.
fn driver_interrupted_while_asking() -> (Arc<MockDriver>, HookReply) {
    let hook_reply = HookReply::default();
    let slot = hook_reply.clone();
    let driver = MockDriver::with_prompt(move |mut ctx, _index, _blocks| {
        let slot = slot.clone();
        Box::pin(async move {
            let url = read_hook_url(&ctx.record.settings_path).await?;
            let hook_body = json!({"session_id": "s-sdk-cancel", "tool_name": "Bash", "tool_input": {"command": "sleep 5"}});
            let mut hook = tokio::spawn(async move { post_url(&url, &hook_body).await });
            tokio::select! {
                _ = &mut hook => return Ok(TurnOutcome::end_turn()),
                _ = ctx.cancel_rx.changed() => {}
            }
            // The server has to answer the hook itself, because the client's answer may never come.
            let settled = tokio::time::timeout(Duration::from_secs(2), hook).await;
            let Ok(Ok(Ok(reply))) = settled else {
                return Err(DriverError::general(
                    "hook did not settle promptly on cancel",
                ));
            };
            *lock(&slot) = reply.json().ok();
            Err(DriverError {
                kind: DriverErrorKind::General,
                message: "interrupted by user".to_owned(),
                detail: "Interrupt".to_owned(),
                hook_kind: None,
            })
        })
    });
    (driver, hook_reply)
}

/// What the client has seen so far of the only permission request.
#[derive(Clone, Default)]
struct OpenPermission {
    arrived: Arc<Notify>,
    cancel_handled: Arc<Notify>,
    cancelled: Arc<AtomicBool>,
}

impl OpenPermission {
    async fn respond_when_cancelled(
        self,
        responder: Responder<RequestPermissionResponse>,
    ) -> agent_client_protocol::Result<()> {
        let cancellation = responder.cancellation();
        tokio::select! {
            () = cancellation.cancelled() => {
                self.cancelled.store(true, Ordering::SeqCst);
                self.cancel_handled.notify_one();
            }
            () = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
        responder.respond(RequestPermissionResponse::new(
            RequestPermissionOutcome::Cancelled,
        ))
    }
}

async fn notified_in_time(event: &Notify) -> Result<(), AcpError> {
    tokio::time::timeout(Duration::from_secs(2), event.notified())
        .await
        .map_err(|_| AcpError::internal_error())
}

async fn prompt_and_cancel(
    streams: impl ConnectTo<Client> + 'static,
    permission: OpenPermission,
) -> agent_client_protocol::Result<StopReason> {
    let requested = permission.clone();
    Client
        .v1()
        .on_receive_request(
            async move |_request: RequestPermissionRequest,
                        responder,
                        connection: ConnectionTo<Agent>| {
                requested.arrived.notify_one();
                // The SDK dispatches on a single loop, so waiting here would hold up `$/cancel_request`.
                connection.spawn(requested.clone().respond_when_cancelled(responder))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(streams, async move |connection: ConnectionTo<Agent>| {
            let session_id = open_session(&connection).await?;
            let prompt = connection.send_request(text_prompt(&session_id, "sleep")?);
            notified_in_time(&permission.arrived).await?;
            tokio::time::sleep(Duration::from_millis(50)).await;
            connection.send_notification(CancelNotification::new(session_id))?;
            let finished = prompt.block_task().await?;
            // Returning closes the connection, which could cut off `$/cancel_request`.
            notified_in_time(&permission.cancel_handled).await?;
            Ok(finished.stop_reason)
        })
        .await
}

#[tokio::test]
async fn official_client_session_cancel_during_permission_hook_settles_deny_and_cancels_prompt()
-> TestResult {
    let (driver, hook_reply) = driver_interrupted_while_asking();
    let (streams, server_task) = serve(driver);
    let permission = OpenPermission::default();
    let stop_reason = prompt_and_cancel(streams, permission.clone())
        .await
        .map_err(|error| format!("sdk client failed: {error}"))?;

    assert_eq!(stop_reason, StopReason::Cancelled);
    assert_eq!(recorded_decision(&hook_reply)?, denied("Cancelled by user"));
    assert!(
        permission.cancelled.load(Ordering::SeqCst),
        "client did not observe $/cancel_request for outstanding permission request"
    );
    server_task.abort();
    Ok(())
}
