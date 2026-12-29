//! The agent's standard files: pipes, or the terminal that the host made the watcher's output.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;

use rustix::stdio::dup2_stdout;
use tokio::io::AsyncWriteExt;
use tokio::net::unix::pipe;

/// Gives the agent the watcher's standard output as its standard input, output and error, and its
/// input: a pipe, or the terminal itself with a session of its own.
pub(super) fn attach(
    command: &mut std::process::Command,
    terminal: bool,
) -> io::Result<Option<pipe::Sender>> {
    // The host waits for the end of the output, so only the agent may hold it open.
    let output = io::stdout().as_fd().try_clone_to_owned()?;
    dup2_stdout(File::options().write(true).open("/dev/null")?)?;
    if terminal {
        command
            .stdin(output.try_clone()?)
            .stdout(output.try_clone()?)
            .stderr(output);
        give_terminal(command);
        return Ok(None);
    }
    let (agent_input, input) = io::pipe()?;
    let input = pipe::Sender::from_owned_fd(input.into())?;
    command.stdin(agent_input).stdout(output).process_group(0);
    Ok(Some(input))
}

/// Gives the agent a session of its own, with the terminal as its controlling terminal, in place of
/// a process group of its own.
#[expect(
    unsafe_code,
    reason = "setsid and TIOCSCTTY are the only way to give the agent the terminal"
)]
fn give_terminal(command: &mut std::process::Command) {
    // SAFETY: both calls are async-signal-safe, and the child's standard files are set by then.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            rustix::process::ioctl_tiocsctty(rustix::stdio::stdin())?;
            Ok(())
        });
    }
}

/// Writes what the host sent on to the agent; a terminal agent gets nothing from the host.
pub(super) async fn forward(
    input: &mut Option<&mut pipe::Sender>,
    unread: &mut VecDeque<u8>,
) -> io::Result<()> {
    match input {
        Some(sender) => sender.write_buf(unread).await.map(|_| ()),
        None => std::future::pending().await,
    }
}
