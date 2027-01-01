//! Agents that run on a terminal of their own.

use std::error::Error;
use std::io::Write as _;
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

use evomix_host::{Process, Pty};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::TestResult;
use crate::app::app;
use crate::cleanup::{assert_gone, is_running};
use crate::support::in_time;

/// An order that runs a shell script as an agent on a terminal.
pub fn agent(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).env("PATH", "/usr/bin:/bin");
    command
}

/// Starts a script on a terminal.
async fn start(script: &str) -> TestResult<(Process, Pty)> {
    let (process, terminal) = Process::start_terminal(&agent(script), 50, 200).await?;
    Ok((process, terminal.master))
}

/// Reads from the terminal until `expected` has arrived, and returns what came up to its end.
async fn read_until(master: &Pty, expected: &str) -> TestResult<String> {
    let read = async {
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let text = String::from_utf8_lossy(&got).into_owned();
            if text.contains(expected) {
                return Ok::<_, std::io::Error>(text);
            }
            let count = master.read(&mut buf).await?;
            assert!(count > 0, "the terminal ended before {expected:?} arrived");
            got.extend_from_slice(&buf[..count]);
        }
    };
    Ok(in_time(read).await??)
}

/// Reads the terminal to its end.
async fn read_to_end(master: &Pty) -> TestResult<Vec<u8>> {
    let read = async {
        let mut got = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            let count = master.read(&mut buf).await?;
            if count == 0 {
                return Ok::<_, std::io::Error>(got);
            }
            got.extend_from_slice(&buf[..count]);
        }
    };
    Ok(in_time(read).await??)
}

#[tokio::test]
async fn a_terminal_agent_gets_the_terminal_with_its_size_and_a_session_of_its_own() -> TestResult {
    let script = "stty raw -echo; set -- $(ps -o pid=,pgid=,tpgid= -p $$); \
        echo \"text $1 $2 $3 $(stty size)\"; sleep 30";
    let (process, master) = start(script).await?;
    let line = read_until(&master, "\n").await?;
    let fields: Vec<&str> = line.trim().split(' ').collect();
    assert_eq!(fields.len(), 6, "{line:?}");
    assert_eq!(fields[0], "text");
    assert_eq!(fields[1], fields[2], "its group is its own: {line:?}");
    assert_eq!(
        fields[1], fields[3],
        "it is in front of its terminal: {line:?}"
    );
    assert_eq!(&fields[4..], ["50", "200"]);

    let end = in_time(process.stop()).await??;
    assert_eq!(end.status.signal(), Some(1), "SIGHUP ends it");
    Ok(())
}

#[tokio::test]
async fn stopping_a_terminal_agent_hangs_it_up() -> TestResult {
    let script = "stty raw -echo; trap 'echo text hup; exit 0' HUP; echo text ready; \
        while :; do sleep 0.1; done";
    let (process, master) = start(script).await?;
    read_until(&master, "text ready\n").await?;

    let stopping = tokio::spawn(async move { process.stop().await });
    let said = read_until(&master, "text hup\n").await?;
    assert!(said.contains("text hup"));
    let end = in_time(stopping).await???;
    assert!(end.status.success());
    assert!(!end.by_itself);
    Ok(())
}

#[tokio::test]
async fn a_terminal_agent_can_still_write_a_lot_when_it_is_hung_up() -> TestResult {
    let payload = vec![b'x'; 200_000];
    let mut file = tempfile::NamedTempFile::new()?;
    file.write_all(&payload)?;
    let script = format!(
        "stty raw -echo; trap \"cat '{}'; exit 0\" HUP; echo text ready; while :; do read line; done",
        file.path().display()
    );
    let (process, master) = start(&script).await?;
    read_until(&master, "text ready\n").await?;

    let stopping = tokio::spawn(async move { process.stop().await });
    let said = read_to_end(&master).await?;
    let end = in_time(stopping).await???;
    assert!(end.status.success());
    assert_eq!(said.len(), payload.len());
    assert!(said.iter().all(|&byte| byte == b'x'));
    Ok(())
}

#[tokio::test]
async fn stopping_a_terminal_agent_removes_what_it_started() -> TestResult {
    // The child ignores the hang-up, so only the removal can end it.
    let script = "stty raw -echo; (trap '' HUP; exec sleep 600) & echo \"text child $!\"; \
        echo text ready; sleep 600";
    let (process, master) = start(script).await?;
    let said = read_until(&master, "text ready\n").await?;
    let child: u32 = said
        .split("text child ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("")
        .parse()?;
    assert!(is_running(child).await?);

    in_time(process.stop()).await??;
    assert_gone(&[child]).await
}

/// Sends a signal to a process, and tells whether it was taken.
async fn send_signal(signal: &str, pid: u32) -> TestResult<bool> {
    let mut command = Command::new("kill");
    Ok(command
        .args([signal, &pid.to_string()])
        .status()
        .await?
        .success())
}

#[tokio::test]
async fn a_paused_terminal_agent_is_not_taken_for_one_that_has_ended() -> TestResult {
    let script = "stty raw -echo; echo \"text $$\"; while :; do read line; done";
    let (mut process, master) = start(script).await?;
    let said = read_until(&master, "\n").await?;
    let pid: u32 = said.trim().strip_prefix("text ").unwrap_or("").parse()?;

    assert!(send_signal("-STOP", pid).await?);
    // A paused agent has not ended, so the watcher must report no end for it.
    let ended = timeout(Duration::from_millis(300), process.ended()).await;
    assert!(ended.is_err(), "a paused agent was taken for ended");
    assert!(is_running(pid).await?);

    assert!(send_signal("-CONT", pid).await?);
    let end = in_time(process.stop()).await??;
    assert_eq!(end.status.signal(), Some(1));
    Ok(())
}

#[tokio::test]
async fn a_terminal_agent_that_ends_by_itself_is_reported() -> TestResult {
    let script = "stty raw -echo; echo text bye; exit 3";
    let (mut process, master) = start(script).await?;
    let said = read_until(&master, "text bye\n").await?;
    assert!(said.contains("text bye"));

    in_time(process.ended()).await?;
    let end = in_time(process.stop()).await??;
    assert!(end.by_itself);
    assert_eq!(end.status.code(), Some(3));
    Ok(())
}

#[tokio::test]
async fn a_terminal_agent_that_heeds_neither_hangup_nor_termination_is_killed() -> TestResult {
    let script = "trap '' HUP TERM; stty raw -echo; echo text ready; while :; do sleep 1; done";
    let (process, master) = start(script).await?;
    read_until(&master, "text ready\n").await?;

    let started = Instant::now();
    let end = in_time(process.stop()).await??;
    assert_eq!(end.status.signal(), Some(9));
    assert!(started.elapsed() >= Duration::from_secs(4));
    Ok(())
}

#[tokio::test]
async fn the_host_writes_to_the_agent_through_the_terminal() -> TestResult {
    let script = "stty raw -echo; echo text ready; read -r line; echo \"text got $line\"";
    let (process, master) = start(script).await?;
    read_until(&master, "text ready\n").await?;

    master.write_all(b"hello\n").await?;
    let said = read_until(&master, "text got hello\n").await?;
    assert!(said.contains("text got hello"));
    in_time(process.stop()).await??;
    Ok(())
}

#[tokio::test]
async fn a_terminal_agent_that_cannot_start_is_reported() -> TestResult {
    let mut command = Command::new("/nonexistent/agent");
    command.env("PATH", "/usr/bin:/bin");
    let result = Process::start_terminal(&command, 50, 200).await;
    let Err(error) = result else {
        panic!("a program that cannot start was not reported");
    };
    assert!(error.to_string().contains("No such file"), "{error}");
    Ok(())
}

/// Stands in for the app: starts a terminal agent with children and waits to be killed.
#[tokio::test]
#[ignore = "runs until it is killed"]
async fn an_app_with_a_terminal_agent() -> TestResult {
    let script = "stty raw -echo; sleep 600 & echo \"text $!\"; \
        perl -e 'use POSIX \"setsid\"; setsid; sleep 600' & echo \"text $!\"; \
        echo \"text $$\"; echo text ready; sleep 600";
    let (_process, master) = start(script).await?;
    let said = read_until(&master, "text ready\n").await?;
    let pids: Vec<&str> = said
        .lines()
        .filter_map(|line| line.strip_prefix("text "))
        .filter(|rest| *rest != "ready")
        .collect();
    println!("\nprocesses {}", pids.join(" "));
    std::future::pending::<()>().await;
    Ok(())
}

#[tokio::test]
async fn killing_the_app_ends_a_terminal_agent_and_what_it_started() -> TestResult {
    let test = "terminal::an_app_with_a_terminal_agent";
    let mut app = app(&std::env::current_exe()?, test)
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let output = app.stdout.take().ok_or("the app has no output")?;
    let mut lines = BufReader::new(output).lines();
    let processes = in_time(async {
        loop {
            let line = lines.next_line().await?.ok_or("the app has ended")?;
            if let Some(numbers) = line.strip_prefix("processes ") {
                let parsed: Result<Vec<u32>, _> = numbers.split(' ').map(str::parse).collect();
                return Ok::<_, Box<dyn Error>>(parsed?);
            }
        }
    })
    .await??;
    for process in &processes {
        assert!(is_running(*process).await?);
    }

    // A program that kills an app often kills its whole process group.
    let group = app.id().ok_or("the app has ended")?.to_string();
    let mut kill = Command::new("sh");
    kill.args(["-c", r#"kill -9 "-$0""#, &group]);
    assert!(kill.status().await?.success());
    assert_gone(&processes).await
}
