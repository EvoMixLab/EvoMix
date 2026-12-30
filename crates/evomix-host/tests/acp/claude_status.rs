//! The Program Status Protocol on a real terminal: the driver answers once, before it is ready.

use std::time::Duration;

use crate::TestResult;
use crate::claude_session::open;

#[tokio::test]
async fn the_status_question_is_answered_only_until_the_first_idle_report() -> TestResult {
    let session = open().await?;

    let reply = session.prompt("ask status again").await?;

    assert_eq!(reply["result"]["stopReason"], "end_turn", "{reply}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let answered = session.fake.events("answered");
    assert_eq!(
        answered.len(),
        1,
        "only the question at the start was answered"
    );
    assert!(
        session.fake.events("answered-again").is_empty(),
        "the question after idle got no answer"
    );
    session.client.shutdown_and_join().await??;
    Ok(())
}
