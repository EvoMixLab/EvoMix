//! A program of its own that starts an agent, and removes it with everything that it started.
//!
//! It is a copy of the app, because macOS asks for permissions in the name of the program that is
//! responsible for an agent.

mod ending;
mod family;
mod input;
mod message;
mod stdio;
#[cfg_attr(target_os = "linux", path = "watcher/linux.rs")]
#[cfg_attr(target_os = "macos", path = "watcher/macos.rs")]
mod system;

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::mem::take;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream as BlockingStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{env, io};

use rustix::io::Errno;
use rustix::process::{
    Pid, Signal, WaitOptions, WaitStatus, getpid, getppid, kill_process_group,
    test_kill_process_group, wait,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf, pipe};
use tokio::process::Command;
use tokio::signal::unix::{Signal as SignalStream, SignalKind, signal};
use tokio::time::sleep;

use self::ending::end_all;
use self::family::{Running, family};
use self::input::{write, write_during, write_rest};
use self::message::report_for;
pub use self::message::{Order, Report, SOMETHING_LEFT, line};
use self::stdio::attach;
use self::system::has_ended;

/// Only a watcher has this variable.
const STAGE: &str = "EVOMIX_WATCHER";
/// Not the app's name, or a command that ends the app by name would end its watchers too.
const NAME: &str = "agent-watcher";

/// How often to look whether the host is still there.
const HOST_PAUSE: Duration = Duration::from_secs(5);

/// Calls the function before `main`, so that a copy of the app never opens a window.
#[expect(unsafe_code, reason = "the system calls whatever this section holds")]
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static HOOK: extern "C" fn() = become_watcher;

/// Whether that has worked, here and so in every copy of this program.
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Starts this program once more, as a watcher.
pub fn command() -> io::Result<Command> {
    // Without the hook the copy would be another app, which would start copies of its own.
    if !HOOKED.load(Ordering::Relaxed) {
        return Err(io::Error::other("this build of EvoMix cannot watch agents"));
    }
    let mut command = Command::new(env::current_exe()?);
    // In a group of its own, neither Ctrl-C in a terminal nor a signal from the agent hits it.
    command.env(STAGE, "1").process_group(0);
    // On macOS the watcher starts again under its new name; on Linux the first arguments stay.
    #[cfg(target_os = "linux")]
    command.arg0(NAME);
    Ok(command)
}

extern "C" fn become_watcher() {
    HOOKED.store(true, Ordering::Relaxed);
    let Some(stage) = env::var_os(STAGE) else {
        return;
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let result = runtime.and_then(|runtime| runtime.block_on(run(&stage)));
    if let Err(error) = &result {
        eprintln!("the watcher failed: {error}");
    }
    std::process::exit(i32::from(result.is_err()));
}

type Lifeline = BufReader<OwnedReadHalf>;

async fn run(stage: &OsStr) -> io::Result<()> {
    let lifeline = BlockingStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    lifeline.set_nonblocking(true)?;
    let (lifeline, mut host) = UnixStream::from_std(lifeline)?.into_split();
    let mut lifeline = BufReader::new(lifeline);
    let (mut watcher, input) = match Watcher::start(stage, &mut lifeline).await {
        Ok(started) => started,
        Err(error) => return tell(&mut host, &Report::Failed(error.to_string())).await,
    };
    // A host that has died does not need the answer, but the agent still has to go.
    let _ = tell(&mut host, &Report::Started(watcher.agent.as_raw_pid())).await;
    let ended = watcher.pass_on(&mut lifeline, input.as_ref()).await;
    if !matches!(ended, Ok(false)) {
        // The host takes no more messages now, although the removal can take seconds.
        let _ = tell(&mut host, &Report::Ended).await;
    }
    let last = watcher.finish(input, ended.err()).await;
    tell(&mut host, &last).await
}

async fn tell(host: &mut OwnedWriteHalf, report: &Report) -> io::Result<()> {
    host.write_all(&line(report)?).await
}

/// Fails when this program cannot see the others, because it would believe that nothing is left.
fn find_host() -> io::Result<Option<Pid>> {
    let host = getppid();
    let running = system::running()?;
    if running.iter().any(|program| Some(program.id) == host) {
        return Ok(host);
    }
    let problem = "EvoMix cannot see which programs are running";
    Err(io::Error::other(problem))
}

/// Gives these signals a handler. The agent would inherit it if they were ignored.
fn outlive_signals() -> io::Result<()> {
    for kind in [
        SignalKind::hangup(),
        SignalKind::interrupt(),
        SignalKind::terminate(),
        SignalKind::pipe(),
    ] {
        drop(signal(kind)?);
    }
    Ok(())
}

struct Watcher {
    host: Option<Pid>,
    agent: Pid,
    /// The agent's process group, for as long as it has a member.
    group: Option<Pid>,
    /// How the agent ended.
    status: Option<WaitStatus>,
    /// Tells when a child has ended.
    children: SignalStream,
    /// What was there at the last look.
    known: Vec<Running>,
    /// What the agent has not read yet.
    unread: VecDeque<u8>,
}

impl Watcher {
    /// Starts the agent that the host orders; the input is none when the agent runs on a terminal,
    /// which the host writes to itself.
    async fn start(
        stage: &OsStr,
        lifeline: &mut Lifeline,
    ) -> io::Result<(Self, Option<pipe::Sender>)> {
        system::take_charge(stage)?;
        let host = find_host()?;
        outlive_signals()?;
        let children = signal(SignalKind::child())?;
        let mut order = Vec::new();
        lifeline.read_until(b'\n', &mut order).await?;
        let order = serde_json::from_slice::<Order>(&order)?;
        let terminal = order.terminal;
        let mut command = order.command();
        let input = attach(&mut command, terminal)?;
        // Nothing may fail after this, because the agent would go on without a watcher.
        let agent = Pid::from_child(&command.spawn()?);
        let watcher = Self {
            host,
            agent,
            group: Some(agent),
            status: None,
            children,
            known: Vec::new(),
            unread: VecDeque::new(),
        };
        Ok((watcher, input))
    }

    /// Hands the agent what the host sends, until the host closes the socket or dies. Returns whether
    /// the agent has ended or closed its input before that, and an error when a message could not be
    /// passed on. A terminal has no input to pass on.
    async fn pass_on(
        &mut self,
        lifeline: &mut Lifeline,
        input: Option<&pipe::Sender>,
    ) -> io::Result<bool> {
        let agent = self.agent;
        while self.status.is_none() {
            tokio::select! {
                read = lifeline.fill_buf() => match read {
                    Ok(bytes) if !bytes.is_empty() => {
                        if input.is_some() {
                            self.unread.extend(bytes);
                        }
                        let length = bytes.len();
                        lifeline.consume(length);
                    }
                    _ => break,
                },
                written = forward(input, &mut self.unread, agent),
                    if input.is_some() && !self.unread.is_empty() =>
                {
                    if !written? {
                        return Ok(true);
                    }
                }
                _ = self.children.recv() => {
                    self.reap();
                }
                // The app may have started another program at a moment when it inherits the socket.
                () = sleep(HOST_PAUSE) => if getppid() != self.host {
                    break;
                },
            }
        }
        // The agent may have ended at the same moment.
        self.reap();
        Ok(self.status.is_some())
    }

    /// Removes everything that is left of the agent. An error from `pass_on` goes into the report.
    async fn finish(mut self, input: Option<pipe::Sender>, error: Option<io::Error>) -> Report {
        // The end of the input makes the agent go, and it may take with it what leads to the others.
        let _ = self.look();
        let (all_gone, written) = match input {
            Some(input) => {
                let (unread, agent) = (take(&mut self.unread), self.agent);
                let rest = write_rest(input, unread, || has_ended(agent));
                write_during(end_all(|| self.look()), rest).await
            }
            // A terminal has no input to close: a hang-up asks the agent to go, if it is still there.
            None => {
                if self.status.is_none() {
                    let _ = kill_process_group(self.agent, Signal::HUP);
                }
                (end_all(|| self.look()).await, Ok(()))
            }
        };
        if !matches!(all_gone, Ok(true)) && self.status.is_none() {
            let _ = kill_process_group(self.agent, Signal::KILL);
        }
        let status = self.status.map(|status| status.as_raw());
        report_for(all_gone, status, error.or(written.err()))
    }

    /// Finds what is left of the agent. Returns nothing when there is no sign of it.
    fn look(&mut self) -> io::Result<Option<Vec<Pid>>> {
        let has_children = self.reap();
        self.known = family(getpid(), self.group, &self.known, system::running()?);
        // Once the group has no member, another program can get its number.
        self.group = self
            .group
            .filter(|group| test_kill_process_group(*group) != Err(Errno::SRCH));
        let left: Vec<Pid> = self.known.iter().map(|program| program.id).collect();
        // The system knows of every child, even one that the list of programs has missed.
        Ok((has_children || !left.is_empty()).then_some(left))
    }

    /// Takes leave of the children that have ended, which on Linux are also the orphans. Returns
    /// whether any are left.
    fn reap(&mut self) -> bool {
        loop {
            match wait(WaitOptions::NOHANG) {
                Ok(Some((child, status))) if child == self.agent => {
                    self.status.get_or_insert(status);
                }
                Ok(Some(_)) => (),
                Ok(None) => return true,
                Err(error) => return error != Errno::CHILD,
            }
        }
    }
}

/// Writes what the host sent on to the agent; a terminal agent gets nothing from the host.
async fn forward(
    input: Option<&pipe::Sender>,
    unread: &mut VecDeque<u8>,
    agent: Pid,
) -> io::Result<bool> {
    match input {
        Some(sender) => write(sender, unread, || has_ended(agent)).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watcher(host: Option<Pid>) -> io::Result<Watcher> {
        Ok(Watcher {
            host,
            agent: getpid(),
            group: None,
            status: None,
            children: signal(SignalKind::child())?,
            known: Vec::new(),
            unread: VecDeque::new(),
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_dead_host_is_noticed_even_if_the_socket_stays_open() -> io::Result<()> {
        let (_open, lifeline) = UnixStream::pair()?;
        let (input, _agent_input) = pipe::pipe()?;
        let mut watcher = watcher(Pid::from_raw(i32::MAX))?;

        let mut lifeline = BufReader::new(lifeline.into_split().0);
        let passing_on = watcher.pass_on(&mut lifeline, Some(&input));
        let agent_has_ended = tokio::time::timeout(Duration::from_secs(60), passing_on).await??;
        assert!(!agent_has_ended);
        Ok(())
    }
}
