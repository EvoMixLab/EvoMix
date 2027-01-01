use std::time::Duration;

use agent_client_protocol::v1::schema::{AvailableCommandsUpdate, UsageUpdate};

use super::*;

fn tool_update(id: &str) -> SessionUpdate {
    SessionUpdate::ToolCall(ToolCall::new(id.to_owned(), "Run".to_owned()))
}

fn queue_sink(sender: mpsc::Sender<QueueItem>, budget_bytes: usize) -> ChannelQueueSink {
    ChannelQueueSink {
        session_id: SessionId::new("session-1".to_owned()),
        sender,
        budget: Arc::new(Semaphore::new(budget_bytes)),
        notices: ClientNotices::default(),
        own_work: Arc::new(OwnWorkState::default()),
        loss: Arc::new(UpdateLoss::untracked()),
    }
}

#[tokio::test]
async fn a_full_channel_makes_the_next_update_wait() -> Result<(), Box<dyn std::error::Error>> {
    let (sender, mut receiver) = mpsc::channel(1);
    let updates = UpdateSender::from_channel(sender);
    updates.send(tool_update("tool-1")).await?;

    let blocked = tokio::time::timeout(
        Duration::from_millis(50),
        updates.send(tool_update("tool-2")),
    )
    .await;
    assert!(blocked.is_err(), "a full channel must hold the next update");

    assert!(receiver.recv().await.is_some());
    Ok(())
}

#[tokio::test]
async fn a_queued_update_holds_its_bytes_until_the_forwarder_takes_it()
-> Result<(), Box<dyn std::error::Error>> {
    let first = tool_update("tool-1");
    let size = serde_json::to_vec(&first)?.len();
    let (sender, mut queued) = mpsc::channel(8);
    let updates = UpdateSender::new(queue_sink(sender, size));
    updates.send(first).await?;

    let second_updates = updates.clone();
    let second = tokio::spawn(async move { second_updates.send(tool_update("tool-2")).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        !second.is_finished(),
        "the first update holds the whole budget, so the second one waits"
    );

    let taken = queued.recv().await.ok_or("the first update is queued")?;
    drop(taken);
    second.await??;
    Ok(())
}

#[tokio::test]
async fn an_allowed_update_is_queued_as_its_session_notification()
-> Result<(), Box<dyn std::error::Error>> {
    let (sender, mut queued) = mpsc::channel(8);
    let updates = UpdateSender::new(queue_sink(sender, UPDATE_BYTE_BUDGET));
    updates.send(tool_update("tool-1")).await?;
    match queued.recv().await.ok_or("the update is queued")? {
        QueueItem::Notification(notification, _charge) => {
            assert_eq!(notification.method(), "session/update");
            assert_eq!(notification.params()["sessionId"], "session-1");
        }
        QueueItem::Barrier(_) => return Err("an update is queued as a notification".into()),
    }
    Ok(())
}

#[test]
fn only_the_verified_core_updates_are_allowed() -> Result<(), Box<dyn std::error::Error>> {
    assert!(is_allowed_m1_update(&tool_update("tool-1")));
    let usage = SessionUpdate::UsageUpdate(UsageUpdate::new(1, 2));
    assert!(
        !is_allowed_m1_update(&usage),
        "usage_update stays off the wire until it is mapped and schema-tested"
    );
    let commands = SessionUpdate::AvailableCommandsUpdate(AvailableCommandsUpdate::new(Vec::new()));
    assert!(
        !is_allowed_m1_update(&commands),
        "available_commands_update is not in the M1 update set"
    );
    Ok(())
}

#[tokio::test]
async fn a_disallowed_update_is_refused_and_named() -> Result<(), Box<dyn std::error::Error>> {
    let (sender, mut queued) = mpsc::channel(8);
    let updates = UpdateSender::new(queue_sink(sender, UPDATE_BYTE_BUDGET));
    let usage = SessionUpdate::UsageUpdate(UsageUpdate::new(1, 2));
    let refusal = updates
        .send(usage)
        .await
        .err()
        .ok_or("usage_update must be refused, not queued")?;
    assert!(
        refusal.message.contains("usage_update"),
        "the refusal names the kind: {}",
        refusal.message
    );
    assert!(
        queued.try_recv().is_err(),
        "a refused update never reaches the forwarder"
    );
    Ok(())
}

#[tokio::test]
async fn a_sender_made_from_a_channel_refuses_a_notice() -> Result<(), Box<dyn std::error::Error>> {
    let (sender, mut queued) = mpsc::channel(8);
    let updates = UpdateSender::from_channel(sender);
    assert!(
        updates.message_taken().await.is_err(),
        "a channel sender passes on updates only"
    );
    assert!(
        queued.try_recv().is_err(),
        "a refused notice never reaches the forwarder"
    );
    Ok(())
}

#[tokio::test]
async fn a_notice_is_not_queued_for_a_client_that_did_not_ask()
-> Result<(), Box<dyn std::error::Error>> {
    let (sender, mut queued) = mpsc::channel(8);
    let updates = UpdateSender::new(queue_sink(sender, UPDATE_BYTE_BUDGET));
    updates.problem("hook_fault", "lost one event").await?;
    updates.message_taken().await?;
    assert!(
        queued.try_recv().is_err(),
        "nothing is queued for a client that did not ask"
    );
    Ok(())
}
