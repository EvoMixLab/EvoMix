//! The bridge and the real ACP server of this crate, connected by in-memory pipes. Each test opens
//! its own server, with the stand-in driver.

use std::sync::Arc;

use evomix_host::Event;
use serde_json::json;

use crate::TestResult;
use crate::link::{Link, has_ready, has_waiting};
use crate::stand_in::StandIn;
use crate::talk::{failed, finished, started, text};

const DECLINED: &str = "EvoMix cannot ask the person yet, so it declined this.";
const USAGE_LIMIT: &str = "Claude Code has reached its usage limit.\n\
    Wait until the limit is reset, and then send the message again.\n\
    API Error: Rate limit reached";

#[tokio::test]
async fn a_message_with_a_permission_and_a_tool_works_over_the_real_server() -> TestResult {
    let driver = Arc::new(StandIn::default());
    let mut link = Link::open(driver.clone(), None).await?;
    link.read_until(has_ready).await?;
    let events = link.take_events();
    assert!(
        matches!(events.as_slice(), [Event::Ready { .. }]),
        "{events:?}"
    );
    link.send("list files").await?;
    link.read_until(has_waiting).await?;
    assert_turn(&link.take_events())?;
    assert!(!link.start_again, "the session goes on");
    let replies = driver
        .replies
        .lock()
        .map_err(|_| "the replies are poisoned")?
        .clone();
    let decision = json!({"behavior": "deny", "message": DECLINED, "interrupt": false});
    assert_eq!(replies.len(), 1);
    assert_eq!(
        replies[0].pointer("/hookSpecificOutput/decision"),
        Some(&decision)
    );
    Ok(())
}

/// The message is taken. Then come the text, the request that is declined as a tool, and the tool that runs.
fn assert_turn(events: &[Event]) -> TestResult {
    let [
        taken,
        spoken,
        call,
        asked,
        call_end,
        tool,
        tool_end,
        waiting,
    ] = events
    else {
        return Err(format!("eight events, not {events:?}").into());
    };
    assert_eq!(taken, &Event::Taken { through: 1 });
    assert_eq!(spoken, &text("Looking."));
    assert_declined(call, asked, call_end)?;
    assert_eq!(tool, &started("t1", "Bash", r#"{"command":"ls"}"#));
    assert_eq!(tool_end, &finished("t1", "a.txt", false));
    assert_eq!(waiting, &Event::Waiting);
    Ok(())
}

/// The server presents a declined permission as a tool that failed with the reason, and says what
/// Claude Code asked.
fn assert_declined(call: &Event, asked: &Event, call_end: &Event) -> TestResult {
    let Event::ToolStarted { id, tool, input } = call else {
        return Err(format!("the request as a tool, not {call:?}").into());
    };
    assert!(id.starts_with("call_"), "{id}");
    assert_eq!(tool, "Bash");
    assert_eq!(input, r#"{"command":"rm -rf /tmp/x"}"#);
    let Event::Failed(reason) = asked else {
        return Err(format!("a request that is declined, not {asked:?}").into());
    };
    let ends = "which needs your approval. EvoMix cannot ask you yet, so it declined.";
    assert!(
        reason.starts_with("Claude Code asked to run ") && reason.ends_with(ends),
        "{reason}"
    );
    assert_eq!(call_end, &finished(id, DECLINED, true));
    Ok(())
}

#[tokio::test]
async fn a_turn_that_fails_is_reported_over_the_real_server() -> TestResult {
    let mut link = Link::open(Arc::new(StandIn::default()), None).await?;
    link.read_until(has_ready).await?;
    link.take_events();
    link.send("fail").await?;
    link.read_until(has_waiting).await?;
    let taken = Event::Taken { through: 1 };
    assert_eq!(
        link.take_events(),
        [taken, failed(USAGE_LIMIT), Event::Waiting]
    );
    assert!(!link.start_again, "the session goes on");
    Ok(())
}

#[tokio::test]
async fn a_session_resumes_over_the_real_server() -> TestResult {
    let mut link = Link::open(Arc::new(StandIn::default()), Some("earlier")).await?;
    link.read_until(has_ready).await?;
    let session = "earlier".to_owned();
    assert_eq!(link.take_events(), [Event::Ready { session }]);
    Ok(())
}
