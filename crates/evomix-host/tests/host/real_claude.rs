//! A coding task with a real Claude Code, which has to be installed and logged in.

use std::path::Path;
use std::time::Duration;

use evomix_host::{ClaudeCode, Environment, Event, PermissionMode, Program, Session, Setup};
use tokio::time::timeout;

use crate::TestResult;

/// A model may take a while to answer.
const TURN_LIMIT: Duration = Duration::from_secs(600);

/// Reads events until the agent waits for the next message, or until there are no more.
async fn turn(session: &Session, seen: &mut usize) -> TestResult<Vec<Event>> {
    let mut events = Vec::new();
    while !events.contains(&Event::Waiting) {
        let more = timeout(TURN_LIMIT, session.events_after(*seen)).await?;
        if more.is_empty() {
            return Err(format!("the session ended: {events:?}").into());
        }
        *seen += more.len();
        events.extend(more);
    }
    Ok(events)
}

async fn start(program: &Program, setup: &Setup) -> TestResult<(Session, String)> {
    let model = std::env::var("EVOMIX_CLAUDE_MODEL").unwrap_or_else(|_| "haiku".to_owned());
    let agent = ClaudeCode::new(Some(model), Some(PermissionMode::AcceptEdits));
    let session = Session::start(agent, program, setup).await?;
    let first = timeout(TURN_LIMIT, session.events_after(0)).await?;
    let Some(Event::Ready { session: id }) = first.first() else {
        return Err(format!("not ready: {first:?}").into());
    };
    let id = id.clone();
    Ok((session, id))
}

#[tokio::test]
#[ignore = "needs a logged-in Claude Code, and costs money"]
async fn claude_code_does_a_coding_task_and_remembers_it() -> TestResult {
    let shell = std::env::var_os("SHELL").ok_or("SHELL is not set")?;
    let environment = Environment::of_shell(Path::new(&shell)).await?;
    let program = Program::find::<ClaudeCode>(environment).await?;
    let folder = tempfile::tempdir()?;
    let mut setup = Setup {
        folder: folder.path().canonicalize()?,
        resume: None,
    };
    let file = setup.folder.join("sum.py");

    let (session, id) = start(&program, &setup).await?;
    session.send("Create the file sum.py with a function add(a, b) that returns the sum.")?;
    let events = turn(&session, &mut 1).await?;
    session.stop().await;
    let changed = Event::FileChanged { path: file.clone() };
    assert!(events.contains(&changed), "{events:?}");
    assert!(std::fs::read_to_string(&file)?.contains("def add"));
    assert!(!events.iter().any(|event| matches!(event, Event::Failed(_))));
    let used =
        |event: &Event| matches!(event, Event::Usage { output_tokens, .. } if *output_tokens > 0);
    assert!(events.iter().any(used), "{events:?}");

    setup.resume = Some(id.clone());
    let (session, resumed) = start(&program, &setup).await?;
    session.send("Which file did you create? Reply with its name only.")?;
    let events = turn(&session, &mut 1).await?;
    session.stop().await;
    assert_eq!(resumed, id);
    let pieces = events.iter().filter_map(|event| match event {
        Event::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let answer: String = pieces.collect();
    assert!(answer.contains("sum.py"), "{events:?}");
    Ok(())
}
