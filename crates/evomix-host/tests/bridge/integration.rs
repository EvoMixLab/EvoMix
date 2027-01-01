//! The bridge and the real ACP server of this crate, connected by in-memory pipes. Each test opens
//! its own server, with the stand-in driver.

use std::sync::Arc;

use evomix_host::Event;
use evomix_protocol::Answer;

use crate::TestResult;
use crate::link::{Link, has_asked, has_ready, has_waiting};
use crate::stand_in::StandIn;
use crate::talk::{failed, finished, started, text};

const USAGE_LIMIT: &str = "Claude Code has reached its usage limit.\n\
    Wait until the limit is reset, and then send the message again.\n\
    API Error: Rate limit reached";

#[tokio::test]
async fn a_message_with_a_permission_and_a_tool_works_over_the_real_server() -> TestResult {
    let mut link = Link::open(Arc::new(StandIn::default()), None).await?;
    link.read_until(has_ready).await?;
    let events = link.take_events();
    assert!(
        matches!(events.as_slice(), [Event::Ready { .. }]),
        "{events:?}"
    );
    link.send("list files").await?;
    link.read_until(has_asked).await?;
    let events = link.take_events();
    let [taken, spoken, call, asked] = events.as_slice() else {
        return Err(format!("four events, not {events:?}").into());
    };
    assert_eq!(taken, &Event::Taken { through: 1 });
    assert_eq!(spoken, &text("Looking."));
    let Event::ToolStarted { id: call, .. } = call else {
        return Err(format!("the request as a tool, not {call:?}").into());
    };
    assert!(call.starts_with("call_"), "{call}");
    let Event::Asked { id, .. } = asked else {
        return Err(format!("a request, not {asked:?}").into());
    };

    let refusal = Answer::Refuse {
        reason: Some("Only look".to_owned()),
        goes_on: true,
    };
    link.answer(id, &refusal).await?;
    link.read_until(has_waiting).await?;
    // The server shows the refused call as one that has failed with the reason.
    let rest = [
        finished(call, "Only look", true),
        started("t1", "Bash", r#"{"command":"ls"}"#),
        finished("t1", "a.txt", false),
        Event::Waiting,
    ];
    assert_eq!(link.take_events(), rest);
    assert!(!link.start_again, "the session goes on");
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
