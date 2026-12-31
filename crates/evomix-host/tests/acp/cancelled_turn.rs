//! A permission request that arrives after a cancelled turn has ended is asked of the client, not denied.

use std::time::Duration;

use serde_json::json;

use crate::TestResult;
use crate::cancel::driver_waiting_for_cancel;
use crate::wire_session::WireSession;

#[tokio::test]
async fn permission_after_a_cancelled_turn_is_asked_not_denied() -> TestResult {
    let session = WireSession::start(driver_waiting_for_cancel()).await?;
    let pending = session.start_prompt("long task", 1).await?;
    session.cancel().await?;
    let reply = pending.wait().await?;
    assert_eq!(reply["result"]["stopReason"], json!("cancelled"));

    let hook = session.post_permission("Bash", json!({"command": "ls"}), json!([]))?;
    let permission = session
        .client
        .next_permission_within(Duration::from_millis(500))
        .await?;
    let permission = permission
        .ok_or("a permission after the cancelled turn must be asked, not denied as cancelled")?;
    session.select_option(&permission, "allow-once").await?;
    assert_eq!(hook.decision().await?["behavior"], json!("allow"));

    session.client.shutdown_and_join().await??;
    Ok(())
}
