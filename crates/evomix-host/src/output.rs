use std::fs::File;
use std::io::{self, ErrorKind, Seek, Write};
use std::os::unix::fs::FileExt;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group};
use tokio::process::{Child, Command};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// In bytes. Without it, a program that prints without an end would fill the memory.
const OUTPUT_LIMIT: u64 = 300_000_000;

/// Enough to explain a failure, and short enough to show.
const ERROR_LIMIT: u64 = 4096;

/// Runs a program to its end and returns what it printed.
pub async fn output_of(command: &mut Command) -> io::Result<Vec<u8>> {
    let mut running = start(command, Stdio::null())?;
    let status = in_time(running.process.wait()).await?;
    if status.success() {
        read_from(running.output, 0).await
    } else {
        let errors = last_errors(running.errors).await?;
        Err(io::Error::other(format!("{status}\n{errors}")))
    }
}

/// How a program has ended, and what it has printed.
pub struct Ended {
    pub status: ExitStatus,
    pub output: Vec<u8>,
    pub errors: Vec<u8>,
}

impl Ended {
    /// The end of what it wrote to its error output.
    pub fn last_errors(&self) -> String {
        let limit = usize::try_from(ERROR_LIMIT).unwrap_or(usize::MAX);
        let start = self.errors.len().saturating_sub(limit);
        String::from_utf8_lossy(&self.errors[start..])
            .trim()
            .to_owned()
    }

    /// Why it has failed, in its own words if it has said anything.
    pub fn failure(&self) -> String {
        let errors = self.last_errors();
        if errors.is_empty() {
            self.status.to_string()
        } else {
            errors
        }
    }
}

/// Runs a program to its end with this input. When nobody waits for it any more, it goes together with
/// what it has started. On macOS, one that it is starting at that very moment can stay.
pub async fn answer_to(command: &mut Command, input: Vec<u8>) -> io::Result<Ended> {
    answer_within(ANSWER_LIMIT, command, input).await
}

/// Like [`answer_to`], for a program that needs another time than most.
pub async fn answer_within(
    limit: Duration,
    command: &mut Command,
    input: Vec<u8>,
) -> io::Result<Ended> {
    let input = spawn_blocking(move || file_with(&input)).await??;
    let running = start(command.process_group(0), input.into())?;
    let mut group = Group(running.process);
    let status = within(limit, group.0.wait()).await?;
    Ok(Ended {
        status,
        output: read_from(running.output, 0).await?,
        errors: read_from(running.errors, 0).await?,
    })
}

/// A program that leads a process group of its own.
struct Group(Child);

impl Drop for Group {
    fn drop(&mut self) {
        // A program that has ended has no number any more, because another one could have got it.
        let leader = self.0.id().and_then(|id| i32::try_from(id).ok());
        if let Some(leader) = leader.and_then(Pid::from_raw) {
            let _ = kill_process_group(leader, Signal::KILL);
        }
    }
}

/// A program that prints into files. A pipe would stay open for as long as any program that it leaves
/// behind, and a full one would stop it until somebody reads.
struct Running {
    process: Child,
    output: File,
    errors: File,
}

fn start(command: &mut Command, input: Stdio) -> io::Result<Running> {
    let output = tempfile::tempfile()?;
    let errors = tempfile::tempfile()?;
    let process = command
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .kill_on_drop(true)
        .spawn()?;
    Ok(Running {
        process,
        output,
        errors,
    })
}

fn file_with(bytes: &[u8]) -> io::Result<File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(bytes)?;
    file.rewind()?;
    Ok(file)
}

/// Fails when a program takes too long to answer.
pub async fn in_time<T>(answer: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    within(ANSWER_LIMIT, answer).await
}

async fn within<T>(limit: Duration, answer: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    timeout(limit, answer).await.unwrap_or_else(|_| {
        let message = format!("no answer within {} seconds", limit.as_secs());
        Err(io::Error::new(ErrorKind::TimedOut, message))
    })
}

/// The end of what a program wrote to its error output.
pub async fn last_errors(errors: File) -> io::Result<String> {
    let start = errors.metadata()?.len().saturating_sub(ERROR_LIMIT);
    let bytes = read_from(errors, start).await?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}

async fn read_from(file: File, start: u64) -> io::Result<Vec<u8>> {
    let read = move || {
        let length = file.metadata()?.len().saturating_sub(start);
        if length > OUTPUT_LIMIT {
            let limit = OUTPUT_LIMIT / 1_000_000;
            return Err(io::Error::other(format!("it printed more than {limit} MB")));
        }
        let mut bytes = vec![0; usize::try_from(length).map_err(io::Error::other)?];
        // Does not move the position, because a program that is still running would go on printing there.
        file.read_exact_at(&mut bytes, start)?;
        Ok(bytes)
    };
    spawn_blocking(read).await?
}
