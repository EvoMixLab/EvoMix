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

async fn codex(program: &Program, setup: &Setup) -> TestResult<Session> {
    let settings = CodexSettings {
        effort: Some("low".to_owned()),
        approval: Some(ApprovalMode::Auto),
        ..CodexSettings::default()
    };
    Ok(Session::start(Codex::new(settings), program, setup).await?)
}

/// The text that answers one message, in a session of its own.
async fn ask(program: &Program, setup: &Setup, message: &str) -> TestResult<String> {
    let session = codex(program, setup).await?;
    session.send(message)?;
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
    let question = "Which file did you create? Answer with its name only.";
    let answered = ask(&program, &setup, question).await?;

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
    let setup = Setup {
        folder: folder.path().canonicalize()?,
        resume: None,
    };

    let session = codex(&program, &setup).await?;
    session.send("Run `sh server.sh`, and answer in one word.")?;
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

    let last = session.events_after(0).await.pop();
    assert_eq!(last, Some(Event::Stopped));
    assert!(!is_running(pid)?, "process {pid} is still running");
    Ok(())
}
