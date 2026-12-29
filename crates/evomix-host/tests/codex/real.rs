use std::path::Path;
use std::time::Duration;

use evomix_host::{
    ApprovalMode, Codex, CodexSettings, Environment, Event, Program, Session, Setup,
};
use tokio::time::timeout;

use crate::TestResult;

/// The events of one message, and of the start before it.
async fn answer(session: &Session) -> TestResult<Vec<Event>> {
    let mut events = Vec::new();
    while !events.contains(&Event::Waiting) {
        let limit = Duration::from_secs(300);
        let more = timeout(limit, session.events_after(events.len())).await;
        let more = more.map_err(|_| format!("no answer within 5 minutes: {events:?}"))?;
        if more.is_empty() {
            return Err(format!("the session ended: {events:?}").into());
        }
        events.extend(more);
    }
    let failed = events.iter().any(|event| matches!(event, Event::Failed(_)));
    assert!(!failed, "{events:?}");
    Ok(events)
}

fn is_cat(event: &Event) -> bool {
    matches!(event, Event::ToolStarted { tool, input, .. }
        if tool == "shell" && input.contains("cat hello.txt"))
}

fn is_usage(event: &Event) -> bool {
    matches!(event, Event::Usage { input_tokens, .. } if *input_tokens > 0)
}

async fn codex(program: &Program, setup: &Setup) -> TestResult<Session> {
    let settings = CodexSettings {
        approval: Some(ApprovalMode::Auto),
        ..CodexSettings::default()
    };
    Ok(Session::start(Codex::new(settings), program, setup).await?)
}

/// Runs with the Codex and the login of the person who asks for it:
/// `cargo test -p evomix-host --test codex -- --ignored`
#[tokio::test]
#[ignore = "needs Codex and a login, and uses tokens"]
async fn a_real_task_runs_and_its_session_resumes() -> TestResult {
    let shell = std::env::var_os("SHELL").ok_or("SHELL is not set")?;
    let environment = Environment::of_shell(Path::new(&shell)).await?;
    let program = Program::find::<Codex>(environment).await?;
    let folder = tempfile::tempdir()?;
    let mut setup = Setup {
        folder: folder.path().canonicalize()?,
        resume: None,
    };

    let session = codex(&program, &setup).await?;
    session.send(
        "Use apply_patch to create hello.txt that contains only the word hello. \
         Then run `cat hello.txt`, and answer in one word.",
    )?;
    let events = answer(&session).await?;
    session.stop().await;

    let file = setup.folder.join("hello.txt");
    assert!(events.contains(&Event::FileChanged { path: file.clone() }));
    assert_eq!(std::fs::read_to_string(file)?.trim(), "hello");
    assert!(events.iter().any(is_cat), "{events:?}");
    assert!(events.iter().any(is_usage), "{events:?}");
    let Some(Event::Ready { session: id }) = events.first() else {
        return Err(format!("not ready first: {events:?}").into());
    };

    setup.resume = Some(id.clone());
    let session = codex(&program, &setup).await?;
    session.send("Which file did you create? Answer with its name only.")?;
    let answered: String = answer(&session)
        .await?
        .iter()
        .filter_map(|event| match event {
            Event::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    session.stop().await;

    assert!(answered.contains("hello.txt"), "{answered}");
    Ok(())
}
