use std::fs::File;
use std::io::{self, ErrorKind, SeekFrom};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::process::Command;
use tokio::time::timeout;

const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// Enough to explain a failure, and short enough to show.
const ERROR_LIMIT: u64 = 4096;

/// Runs a program to its end and returns what it printed.
///
/// The output goes to files. A pipe would stay open for as long as any program that it leaves behind.
pub async fn output_of(command: &mut Command) -> io::Result<Vec<u8>> {
    let output = tempfile::tempfile()?;
    let errors = tempfile::tempfile()?;
    let mut process = command
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .kill_on_drop(true)
        .spawn()?;
    let status = in_time(process.wait()).await?;
    if status.success() {
        read_from(output, 0).await
    } else {
        let errors = last_errors(errors).await?;
        Err(io::Error::other(format!("{status}\n{errors}")))
    }
}

/// Fails when a program takes too long to answer.
pub async fn in_time<T>(answer: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    timeout(ANSWER_LIMIT, answer).await.unwrap_or_else(|_| {
        let limit = ANSWER_LIMIT.as_secs();
        let message = format!("no answer within {limit} seconds");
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
    let mut file = tokio::fs::File::from_std(file);
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(start)).await?;
    file.read_to_end(&mut bytes).await?;
    Ok(bytes)
}
