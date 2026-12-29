use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as BlockingStream;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::net::unix::pipe;
use tokio::process::{Child, Command};

use crate::output::in_time;

/// The variables that mark everything that one session starts. There are two, because a command line
/// that only names one of them must not count.
const MARK: &str = "EVOMIX_SESSION";
const CHECK: &str = "EVOMIX_SESSION_CHECK";

/// A value that no other session has, so that a watcher finds only what its own agent started.
pub struct Mark(String);

impl Mark {
    pub fn unique() -> Self {
        static SESSIONS: AtomicU64 = AtomicU64::new(0);
        let number = SESSIONS.fetch_add(1, Ordering::Relaxed);
        let time = UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        Self(format!("{}-{number}-{time}", std::process::id()))
    }

    /// The names and values of the variables that carry it.
    pub fn variables(&self) -> [(&'static str, &str); 2] {
        [(MARK, &self.0), (CHECK, &self.0)]
    }
}

/// An agent's program, and a watcher that removes the agent with everything it started.
pub struct Process {
    agent: Child,
    watcher: Child,
    /// The watcher acts when this closes, so it also does when the host dies.
    lifeline: UnixStream,
}

/// The ends of an agent's pipes that belong to the host.
pub struct Streams {
    pub input: pipe::Sender,
    pub output: pipe::Receiver,
    /// Not a pipe, because an agent that writes to a broken pipe exits before the watcher can act.
    pub errors: File,
}

impl Process {
    pub async fn start(mut command: Command, mark: &Mark) -> io::Result<(Self, Streams)> {
        let (agent_input, input) = io::pipe()?;
        let (output, agent_output) = io::pipe()?;
        let errors = tempfile::tempfile()?;
        let (watcher, mut lifeline) =
            start_watcher(mark, input.try_clone()?, output.try_clone()?).await?;
        let group = watcher.id().and_then(|id| i32::try_from(id).ok());
        let agent = command
            .envs(mark.variables())
            .stdin(agent_input)
            .stdout(agent_output)
            .stderr(errors.try_clone()?)
            .process_group(group.ok_or_else(|| io::Error::other("the watcher has ended"))?)
            .spawn()?;
        if let Some(id) = agent.id() {
            // A failure means that the watcher has ended, which `ended` reports.
            let _ = lifeline.write_all(format!("{id}\n").as_bytes()).await;
        }
        let process = Self {
            agent,
            watcher,
            lifeline,
        };
        let streams = Streams {
            input: pipe::Sender::from_owned_fd(input.into())?,
            output: pipe::Receiver::from_owned_fd(output.into())?,
            errors,
        };
        Ok((process, streams))
    }

    /// Whether the agent has not ended by itself.
    pub fn is_running(&mut self) -> bool {
        matches!(self.agent.try_wait(), Ok(None))
    }

    /// Returns when the agent has ended by itself, or when nothing watches it any more.
    pub async fn ended(&mut self) {
        tokio::select! {
            _ = self.agent.wait() => (),
            _ = self.watcher.wait() => (),
        }
    }

    /// Stops the agent, and returns once everything that it started is gone.
    pub async fn stop(mut self) -> io::Result<ExitStatus> {
        // Closing alone is not enough on macOS, where a program that starts at the wrong moment can
        // inherit a copy.
        let _ = self.lifeline.write_all(b"\n").await;
        drop(self.lifeline);
        if self.watcher.wait().await?.success() {
            return self.agent.wait().await;
        }
        let _ = self.agent.kill().await;
        let problem = "some programs that the agent started may still be running";
        Err(io::Error::other(problem))
    }
}

/// Returns when the watcher is ready, so that no agent ever runs without one.
async fn start_watcher(
    mark: &Mark,
    agent_input: io::PipeWriter,
    agent_output: io::PipeReader,
) -> io::Result<(Child, UnixStream)> {
    let (lifeline, input) = BlockingStream::pair()?;
    lifeline.set_nonblocking(true)?;
    let mut lifeline = UnixStream::from_std(lifeline)?;
    // The script is not an argument, because an agent that runs `pkill -f` with a word of the
    // script would hit the watcher.
    let watcher = Command::new("/bin/sh")
        .args(["-c", r#"eval "$SCRIPT""#])
        .env("SCRIPT", include_str!("watcher.sh"))
        .env("LC_ALL", "C")
        .env("MARK", format!("{MARK}={}", mark.0))
        .env("CHECK", format!("{CHECK}={}", mark.0))
        .stdin(OwnedFd::from(input))
        .stdout(agent_input)
        .stderr(agent_output)
        .process_group(0)
        .spawn()?;
    if in_time(lifeline.read(&mut [0; 16])).await? == 0 {
        let problem = "cannot list the running programs with ps, awk and grep";
        return Err(io::Error::other(problem));
    }
    Ok((watcher, lifeline))
}
