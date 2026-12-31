use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as BlockingStream;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Stdio};

use rustix::net::sockopt::set_socket_send_buffer_size;
use rustix::process::{Pid, Signal, kill_process_group};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf, pipe};
use tokio::process::{Child, Command};

use crate::output::{in_time, last_errors};
use crate::pty::Pty;
use crate::watcher::{self, Order, Report, SOMETHING_LEFT};

/// More than a pipe holds, so that the watcher does not slow down a long message.
const SOCKET_BYTES: usize = 256 * 1024;

/// How an agent ended.
pub struct End {
    pub status: ExitStatus,
    /// Whether it had ended, or closed its input, before the host closed the socket.
    pub by_itself: bool,
}

/// The watcher of an agent, which runs the agent's program and removes it with all that it started.
pub struct Process {
    watcher: Child,
    reports: BufReader<OwnedReadHalf>,
    /// The number of the agent, and of the process group that it leads.
    agent: i32,
    /// For an agent on a terminal: closing it asks the watcher to end the agent.
    stop: Option<OwnedWriteHalf>,
}

/// The ends of an agent's streams that belong to the host.
pub struct Streams {
    /// The watcher passes on what comes in here. When it closes, the agent has to go. That also
    /// happens when the host dies.
    pub input: OwnedWriteHalf,
    pub output: pipe::Receiver,
    /// A file, so that nobody has to read it while the agent runs.
    pub errors: File,
}

/// The host's ends of an agent that runs on a terminal.
pub struct TerminalStreams {
    /// The master of the agent's terminal. The host reads and writes here, and goes on reading
    /// while the agent stops. Keep it open until the process has stopped: closing it hangs the
    /// agent up, which counts as the agent ending by itself.
    pub master: Pty,
    /// A file, so that nobody has to read it while the agent runs.
    pub errors: File,
}

impl Process {
    /// Starts an agent. It gets the variables that the command sets, and no others.
    pub async fn start(command: &Command) -> io::Result<(Self, Streams)> {
        let (output, agent_output) = io::pipe()?;
        let output = pipe::Receiver::from_owned_fd(output.into())?;
        let errors = tempfile::tempfile()?;
        let order = Order::new(command.as_std());
        let (process, input) = Self::spawn(&order, agent_output, errors.try_clone()?).await?;
        let streams = Streams {
            input,
            output,
            errors,
        };
        Ok((process, streams))
    }

    /// Starts an agent on a terminal of `rows` by `cols`. The watcher gets the slave as its standard
    /// output, so the terminal does not pass through it.
    pub async fn start_terminal(
        command: &Command,
        rows: u16,
        cols: u16,
    ) -> io::Result<(Self, TerminalStreams)> {
        let (master, slave) = Pty::open(rows, cols)?;
        let errors = tempfile::tempfile()?;
        let order = Order::terminal(command.as_std());
        let (mut process, stop) = Self::spawn(&order, slave, errors.try_clone()?).await?;
        process.stop = Some(stop);
        let terminal = TerminalStreams { master, errors };
        Ok((process, terminal))
    }

    /// Sends the order to a new watcher, and returns once the watcher reports that the agent runs.
    async fn spawn(
        order: &Order,
        output: impl Into<Stdio>,
        errors: File,
    ) -> io::Result<(Self, OwnedWriteHalf)> {
        let (lifeline, far_end) = socket()?;
        let (reports, mut input) = UnixStream::from_std(lifeline)?.into_split();
        let mut reports = BufReader::new(reports);
        let mut watcher = start_watcher(far_end, output, errors.try_clone()?)?;
        let order = watcher::line(order)?;
        let answer = async {
            // This fails when the watcher has failed, and its answer says why.
            let _ = input.write_all(&order).await;
            next_report(&mut reports).await
        };
        let agent = match in_time(answer).await? {
            Some(Report::Started(agent)) => agent,
            Some(Report::Failed(reason)) => return Err(io::Error::other(reason)),
            _ => {
                let status = in_time(watcher.wait()).await?;
                let errors = last_errors(errors).await?;
                return Err(not_watched(status, &errors));
            }
        };
        let process = Self {
            watcher,
            reports,
            agent,
            stop: None,
        };
        Ok((process, input))
    }

    /// Returns when the agent has ended by itself or closed its input, or when nothing watches it any
    /// more.
    pub async fn ended(&mut self) {
        let _ = self.reports.fill_buf().await;
    }

    /// Returns once the agent and everything that it started are gone. For an agent on a terminal
    /// this closes the stop half first: without that, a running agent never ends.
    pub async fn stop(mut self) -> io::Result<End> {
        drop(self.stop.take());
        let mut by_itself = false;
        let last = loop {
            match next_report(&mut self.reports).await {
                Ok(Some(Report::Ended)) => by_itself = true,
                other => break other,
            }
        };
        let _ = self.watcher.wait().await;
        match last {
            Ok(Some(Report::Removed(status))) => {
                let status = ExitStatus::from_raw(status);
                return Ok(End { status, by_itself });
            }
            Ok(Some(Report::Failed(reason))) => return Err(io::Error::other(reason)),
            _ => (),
        }
        // Somebody has killed the watcher, so the rest of the agent's programs cannot be found.
        if let Some(agent) = Pid::from_raw(self.agent) {
            let _ = kill_process_group(agent, Signal::KILL);
        }
        Err(io::Error::other(SOMETHING_LEFT))
    }
}

/// The host's end of the socket, and the watcher's.
fn socket() -> io::Result<(BlockingStream, BlockingStream)> {
    let (host, watcher) = BlockingStream::pair()?;
    host.set_nonblocking(true)?;
    // Without this, macOS takes 8 KiB at once, and then waits for the watcher.
    set_socket_send_buffer_size(&host, SOCKET_BYTES)?;
    Ok((host, watcher))
}

/// Says why a watcher ended before it could watch anything.
fn not_watched(status: ExitStatus, errors: &str) -> io::Error {
    let problem = format!("nothing watches it: {status}\n{errors}");
    io::Error::other(problem.trim_end().to_owned())
}

fn start_watcher(
    lifeline: BlockingStream,
    output: impl Into<Stdio>,
    errors: File,
) -> io::Result<Child> {
    let mut command = watcher::command()?;
    command
        .stdin(OwnedFd::from(lifeline))
        .stdout(output)
        .stderr(errors);
    command.spawn().map_err(|error| {
        let program = command.as_std().get_program().display();
        io::Error::other(format!(
            "EvoMix cannot start its own program {program}: {error}"
        ))
    })
}

/// Returns nothing when the watcher has ended.
async fn next_report(reports: &mut BufReader<OwnedReadHalf>) -> io::Result<Option<Report>> {
    let mut line = String::new();
    match reports.read_line(&mut line).await {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(serde_json::from_str(&line)?)),
        // Linux says this about a watcher that has left something unread.
        Err(error) if error.kind() == ErrorKind::ConnectionReset => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_watcher_that_ends_at_once_is_reported_with_its_end() {
        let status = ExitStatus::from_raw(3 << 8);

        assert_eq!(
            not_watched(status, "something else\n").to_string(),
            "nothing watches it: exit status: 3\nsomething else"
        );
    }

    #[test]
    fn the_socket_takes_as_much_at_once_as_a_pipe() -> io::Result<()> {
        let (mut host, _watcher) = socket()?;

        assert_eq!(host.write(&[0; 64 * 1024])?, 64 * 1024);
        Ok(())
    }

    #[tokio::test]
    async fn a_watcher_that_ends_before_it_has_read_its_order_has_no_answer() -> io::Result<()> {
        let (host, watcher) = UnixStream::pair()?;
        let (reports, mut input) = host.into_split();
        input.write_all(b"an order\n").await?;
        drop(watcher);

        let answer = next_report(&mut BufReader::new(reports)).await?;
        assert!(answer.is_none());
        Ok(())
    }
}
