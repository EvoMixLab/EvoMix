//! The pipe from which the agent reads its messages.

use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::pin::pin;

use tokio::net::unix::pipe::Sender;

/// Writes some of `unread`. Returns false when the agent has closed its input or ended, because then
/// another program that has the same input would get the rest.
pub async fn write(
    input: &Sender,
    unread: &mut VecDeque<u8>,
    has_ended: impl Fn() -> io::Result<bool>,
) -> io::Result<bool> {
    input.writable().await?;
    if has_ended()? {
        return Ok(false);
    }
    match input.try_write(unread.as_slices().0) {
        Ok(written) => {
            unread.drain(..written);
        }
        Err(error) if error.kind() == ErrorKind::WouldBlock => (),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => return Ok(false),
        Err(error) => return Err(error),
    }
    Ok(true)
}

/// Writes all of `unread` for as long as the agent can read it, and then closes the input.
pub async fn write_rest(
    input: Sender,
    mut unread: VecDeque<u8>,
    has_ended: impl Fn() -> io::Result<bool>,
) -> io::Result<()> {
    while !unread.is_empty() && write(&input, &mut unread, &has_ended).await? {}
    Ok(())
}

/// The writing stops being polled as soon as the removal is over, so its last bytes may never
/// reach the agent, but an error it already met is not lost.
pub async fn write_during<T>(
    removal: impl Future<Output = T>,
    writing: impl Future<Output = io::Result<()>>,
) -> (T, io::Result<()>) {
    let mut removal = pin!(removal);
    tokio::select! {
        // Otherwise an error could get lost when both are over at once.
        biased;
        written = writing => (removal.await, written),
        result = &mut removal => (result, Ok(())),
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;
    use std::time::Duration;

    use tokio::io::AsyncReadExt;
    use tokio::net::unix::pipe::pipe;
    use tokio::time::sleep;

    use super::*;

    const REMOVAL: Duration = Duration::from_secs(1);

    /// What the agent gets to read during its removal, and how the writing ends.
    async fn read_after(answer: fn() -> io::Result<bool>) -> io::Result<(String, io::Result<()>)> {
        let (input, mut agent_input) = pipe()?;
        let rest = write_rest(input, VecDeque::from(*b"hello"), answer);
        let ((), written) = write_during(sleep(REMOVAL), rest).await;
        let mut read = String::new();
        agent_input.read_to_string(&mut read).await?;
        Ok((read, written))
    }

    #[tokio::test(start_paused = true)]
    async fn an_agent_that_runs_gets_everything() -> io::Result<()> {
        let (read, written) = read_after(|| Ok(false)).await?;

        assert_eq!(read, "hello");
        written
    }

    #[tokio::test(start_paused = true)]
    async fn an_agent_that_has_ended_gets_nothing() -> io::Result<()> {
        let (read, written) = read_after(|| Ok(true)).await?;

        assert_eq!(read, "");
        written
    }

    #[tokio::test(start_paused = true)]
    async fn without_an_answer_nothing_is_written_and_the_error_is_passed_on() -> io::Result<()> {
        let (read, written) = read_after(|| Err(io::Error::other("no answer"))).await?;

        assert_eq!(read, "");
        assert!(matches!(written, Err(error) if error.to_string() == "no answer"));
        Ok(())
    }

    #[tokio::test]
    async fn an_error_is_not_lost_when_the_removal_is_over_at_once() {
        for _ in 0..64 {
            let failure = async { Err(io::Error::other("no answer")) };
            let ((), written) = write_during(async {}, failure).await;
            assert!(written.is_err());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn writing_does_not_hold_up_the_removal() {
        let (removed, written) = write_during(async { "gone" }, pending()).await;

        assert_eq!(removed, "gone");
        assert!(written.is_ok());
    }
}
