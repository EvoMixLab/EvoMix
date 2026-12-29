use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as BlockingStream;
use std::process::ExitStatus;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::net::unix::pipe;
use tokio::process::{Child, Command};

use crate::output::in_time;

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
    pub async fn start(mut command: Command) -> io::Result<(Self, Streams)> {
        let (agent_input, input) = io::pipe()?;
        let (output, agent_output) = io::pipe()?;
        let errors = tempfile::tempfile()?;
        let (watcher, lifeline) = start_watcher(input.try_clone()?, output.try_clone()?).await?;
        let group = watcher.id().and_then(|id| i32::try_from(id).ok());
        let agent = command
            .stdin(agent_input)
            .stdout(agent_output)
            .stderr(errors.try_clone()?)
            .process_group(group.ok_or_else(|| io::Error::other("the watcher has ended"))?)
            .spawn()?;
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
        .stdin(OwnedFd::from(input))
        .stdout(agent_input)
        .stderr(agent_output)
        .process_group(0)
        .spawn()?;
    if in_time(lifeline.read(&mut [0; 16])).await? == 0 {
        let problem = "cannot list the running programs with ps and awk";
        return Err(io::Error::other(problem));
    }
    Ok((watcher, lifeline))
}
