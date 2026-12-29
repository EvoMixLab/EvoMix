//! Agents that run on a terminal of their own.

use std::os::unix::process::ExitStatusExt;
use std::time::{Duration, Instant};

use evomix_host::Process;
use evomix_host::claude_pty::pty::Pty;
use tokio::net::unix::OwnedWriteHalf;
use tokio::process::Command;

use crate::TestResult;
use crate::cleanup::{assert_gone, is_running};
use crate::support::in_time;

/// An order that runs a shell script as an agent on a terminal.
fn agent(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).env("PATH", "/usr/bin:/bin");
    command
}

/// Starts a script on a terminal; dropping the stop handle asks the watcher to end it.
async fn start(script: &str) -> TestResult<(Process, Pty, OwnedWriteHalf)> {
    let (process, terminal) = Process::start_terminal(&agent(script), 50, 200).await?;
    Ok((process, terminal.master, terminal.stop))
}

/// Reads from the terminal until `expected` has arrived, and returns what came up to its end.
async fn read_until(master: &mut Pty, expected: &str) -> TestResult<String> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let text = String::from_utf8_lossy(&got).into_owned();
        if text.ends_with(expected) {
            return Ok(text);
        }
        let count = master.read(&mut buf).await?;
        assert!(count > 0, "the terminal ended before {expected:?} arrived");
        got.extend_from_slice(&buf[..count]);
    }
}

#[tokio::test]
async fn a_terminal_agent_gets_the_terminal_with_its_size_and_a_session_of_its_own() -> TestResult {
    let script = "stty raw -echo; set -- $(ps -o pid=,pgid=,tpgid= -p $$); \
        echo \"text $1 $2 $3 $(stty size)\"; sleep 30";
    let (process, mut master, stop) = start(script).await?;
    let line = read_until(&mut master, "\n").await?;
    let fields: Vec<&str> = line.trim().split(' ').collect();
    assert_eq!(fields.len(), 6, "{line:?}");
    assert_eq!(fields[0], "text");
    assert_eq!(fields[1], fields[2], "its group is its own: {line:?}");
    assert_eq!(
        fields[1], fields[3],
        "it is in front of its terminal: {line:?}"
    );
    assert_eq!(&fields[4..], ["50", "200"]);

    drop(stop);
    let end = in_time(process.stop()).await??;
    assert_eq!(end.status.signal(), Some(1), "SIGHUP ends it");
    Ok(())
}

#[tokio::test]
async fn stopping_a_terminal_agent_hangs_it_up() -> TestResult {
    let script = "stty raw -echo; trap 'echo text hup; exit 0' HUP; echo text ready; \
        while :; do sleep 0.1; done";
    let (process, mut master, stop) = start(script).await?;
    read_until(&mut master, "text ready\n").await?;

    drop(stop);
    let said = read_until(&mut master, "text hup\n").await?;
    assert!(said.contains("text hup"));
    let end = in_time(process.stop()).await??;
    assert!(end.status.success());
    assert!(!end.by_itself);
    Ok(())
}

#[tokio::test]
async fn stopping_a_terminal_agent_removes_what_it_started() -> TestResult {
    let script = "stty raw -echo; sleep 600 & echo \"text child $!\"; echo text ready; sleep 600";
    let (process, mut master, stop) = start(script).await?;
    let said = read_until(&mut master, "text ready\n").await?;
    let child: u32 = said
        .split("text child ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("")
        .parse()?;
    assert!(is_running(child).await?);

    drop(stop);
    in_time(process.stop()).await??;
    assert_gone(&[child]).await
}

#[tokio::test]
async fn a_terminal_agent_that_ends_by_itself_is_reported() -> TestResult {
    let script = "stty raw -echo; echo text bye; exit 3";
    let (process, mut master, _stop) = start(script).await?;
    let said = read_until(&mut master, "text bye\n").await?;
    assert!(said.contains("text bye"));

    let end = in_time(process.stop()).await??;
    assert!(end.by_itself);
    assert_eq!(end.status.code(), Some(3));
    Ok(())
}

#[tokio::test]
async fn a_terminal_agent_that_heeds_neither_hangup_nor_termination_is_killed() -> TestResult {
    let script = "trap '' HUP TERM; stty raw -echo; echo text ready; while :; do sleep 1; done";
    let (process, mut master, stop) = start(script).await?;
    read_until(&mut master, "text ready\n").await?;

    let started = Instant::now();
    drop(stop);
    let end = in_time(process.stop()).await??;
    assert_eq!(end.status.signal(), Some(9));
    assert!(started.elapsed() >= Duration::from_secs(4));
    Ok(())
}

#[tokio::test]
async fn a_terminal_agent_that_cannot_start_is_reported() -> TestResult {
    let mut command = Command::new("/nonexistent/agent");
    command.env("PATH", "/usr/bin:/bin");
    let result = Process::start_terminal(&command, 50, 200).await;
    assert!(result.is_err());
    Ok(())
}
