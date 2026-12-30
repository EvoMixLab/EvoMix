//! The agent's standard files: pipes, or the terminal that the host made the watcher's output.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;

use rustix::process::{Pid, Signal, kill_process_group};
use rustix::stdio::dup2_stdout;
use tokio::net::unix::pipe;

/// The watcher must not keep the output open: the host waits for its end.
pub(super) fn attach(
    command: &mut std::process::Command,
    terminal: bool,
) -> io::Result<Option<pipe::Sender>> {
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
    input: Option<&pipe::Sender>,
    unread: &mut VecDeque<u8>,
    agent: Pid,
) -> io::Result<bool> {
    match input {
        Some(sender) => {
            super::input::write(sender, unread, || super::system::has_ended(agent)).await
        }
        None => std::future::pending().await,
    }
}

/// Ends the agent: pipes get what is left and are closed, a terminal gets a hang-up if it still runs.
pub(super) async fn end(
    input: Option<pipe::Sender>,
    unread: VecDeque<u8>,
    agent: Pid,
    running: bool,
    removal: impl Future<Output = io::Result<bool>>,
) -> (io::Result<bool>, io::Result<()>) {
    match input {
        Some(input) => {
            let rest = super::input::write_rest(input, unread, || super::system::has_ended(agent));
            super::input::write_during(removal, rest).await
        }
        None => {
            if running {
                let _ = kill_process_group(agent, Signal::HUP);
            }
            (removal.await, Ok(()))
        }
    }
}
