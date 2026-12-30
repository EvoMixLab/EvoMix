use std::path::Path;
use std::time::Duration;

use evomix_host::{
    ApprovalMode, Codex, CodexSettings, Environment, Event, MessageId, Program, Session, Setup,
    Store,
};
use tokio::time::timeout;

use crate::TestResult;

/// The events of one message, and of the start before it.
async fn answer(session: &Session) -> TestResult<Vec<Event>> {
    let mut events = Vec::new();
    let mut last = 0;
    while !events.contains(&Event::Waiting) {
        let limit = Duration::from_secs(300);
        let more = timeout(limit, session.events_after(last)).await;
        let more = more.map_err(|_| format!("no answer within 5 minutes: {events:?}"))??;
        let Some(newest) = more.last() else {
            return Err(format!("the session ended: {events:?}").into());
        };
        last = newest.number;
        events.extend(more.into_iter().map(|entry| entry.event));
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

/// The Codex of the person who runs the test, in the environment of their shell.
async fn installed() -> TestResult<Program> {
    let shell = std::env::var_os("SHELL").ok_or("SHELL is not set")?;
    let environment = Environment::of_shell(Path::new(&shell)).await?;
    Ok(Program::find::<Codex>(environment).await?)
}

fn is_running(process: &str) -> TestResult<bool> {
    let ps = std::process::Command::new("ps")
        .args(["-p", process, "-o", "pid="])
        .output()?;
    Ok(ps.status.success())
}

async fn database(folder: &Path) -> TestResult<Store> {
    Ok(Store::open(&folder.join("sessions.db")).await?)
}

/// Sends the only message of a session.
async fn send(session: &Session, text: &str) -> TestResult {
    session.send(MessageId("first".to_owned()), text).await?;
    Ok(())
}

async fn codex(program: &Program, setup: &Setup, store: &Store) -> TestResult<Session> {
    let settings = CodexSettings {
        effort: Some("low".to_owned()),
        approval: Some(ApprovalMode::Auto),
    };
    let agent = Codex::new(settings);
    Ok(Session::start(agent, program, setup, store).await?)
}

/// The text that answers one message, in a session of its own.
async fn ask(program: &Program, setup: &Setup, store: &Store, message: &str) -> TestResult<String> {
    let session = codex(program, setup, store).await?;
    send(&session, message).await?;
    let events = answer(&session).await?;
    session.stop().await;
    let text = events.iter().filter_map(|event| match event {
        Event::Text(text) => Some(text.as_str()),
        _ => None,
    });
    Ok(text.collect())
}

/// The tests from here on run with the Codex and the login of the person who asks for them:
/// `cargo test -p evomix-host --test codex -- --ignored`
#[tokio::test]
#[ignore = "needs Codex and a login, and uses tokens"]
async fn a_real_task_runs_and_its_session_resumes() -> TestResult {
    let program = installed().await?;
    let folder = tempfile::tempdir()?;
    let data = tempfile::tempdir()?;
    let store = database(data.path()).await?;
    let mut setup = Setup {
        folder: folder.path().canonicalize()?,
        resume: None,
        model: None,
    };

    let session = codex(&program, &setup, &store).await?;
    let task = "Use apply_patch to create hello.txt that contains only the word hello. \
                Then run `cat hello.txt`, and answer in one word.";
    send(&session, task).await?;
    let events = answer(&session).await?;
    session.stop().await;

    let file = setup.folder.join("hello.txt");
    assert!(events.contains(&Event::FileChanged { path: file.clone() }));
    assert_eq!(std::fs::read_to_string(file)?.trim(), "hello");
    assert!(events.iter().any(is_cat), "{events:?}");
    assert!(events.iter().any(is_usage), "{events:?}");
    // The stored message can come before the agent is ready.
    let first = events
        .iter()
        .find(|event| !matches!(event, Event::Message { .. }));
    let Some(Event::Ready { session: id }) = first else {
        return Err(format!("not ready first: {events:?}").into());
    };

    setup.resume = Some(id.clone());
    let question = "Which file did you create? Answer with its name only.";
    let answered = ask(&program, &setup, &store, question).await?;

    assert!(answered.contains("hello.txt"), "{answered}");
    Ok(())
}

/// A script that leaves a server behind, as a command of an agent may do. The server is in a session
/// of its own before its parent ends, so that Codex does not end it with the command.
const SERVER: &str = r#"perl -MPOSIX -e '
    pipe my $gone, my $detached;
    if (my $server = fork) { close $detached; <$gone>; print "pid=$server\n"; exit }
    setsid;
    open STDIN, "<", "/dev/null";
    open STDOUT, ">", "/dev/null";
    open STDERR, ">", "/dev/null";
    close $detached;
    exec "sleep", "300";
'
"#;

#[tokio::test]
#[ignore = "needs Codex and a login, and uses tokens"]
async fn stopping_ends_what_a_command_left_in_the_background() -> TestResult {
    let program = installed().await?;
    let folder = tempfile::tempdir()?;
    std::fs::write(folder.path().join("server.sh"), SERVER)?;
    let data = tempfile::tempdir()?;
    let setup = Setup {
        folder: folder.path().canonicalize()?,
        resume: None,
        model: None,
    };

    let session = codex(&program, &setup, &database(data.path()).await?).await?;
    send(&session, "Run `sh server.sh`, and answer in one word.").await?;
    let events = answer(&session).await?;
    let pid = events.iter().find_map(|event| match event {
        Event::ToolFinished { output, .. } => {
            output.lines().find_map(|line| line.strip_prefix("pid="))
        }
        _ => None,
    });
    let pid = pid.ok_or_else(|| format!("no process: {events:?}"))?;
    assert!(is_running(pid)?, "{events:?}");
    session.stop().await;

    // The last event of the session, which may be on a later page.
    let mut last = None;
    let mut number = 0;
    while let Some(entry) = session.events_after(number).await?.pop() {
        number = entry.number;
        last = Some(entry.event);
    }
    assert_eq!(last, Some(Event::Stopped));
    assert!(!is_running(pid)?, "process {pid} is still running");
    Ok(())
}
