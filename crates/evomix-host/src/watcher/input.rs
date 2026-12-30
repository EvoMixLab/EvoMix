//! The pipe from which the agent reads its messages.

use std::collections::VecDeque;
use std::io::{self, ErrorKind};

use rustix::process::Pid;
use tokio::net::unix::pipe::Sender;

use super::system::has_ended;

/// Writes some of `unread`. An agent that has ended counts as a broken pipe, because another program
/// that has the same input would get the rest.
pub async fn write(input: &Sender, unread: &mut VecDeque<u8>, agent: Pid) -> io::Result<()> {
    input.writable().await?;
    if has_ended(agent)? {
        return Err(ErrorKind::BrokenPipe.into());
    }
    match input.try_write(unread.as_slices().0) {
        Ok(written) => {
            unread.drain(..written);
        }
        Err(error) if error.kind() == ErrorKind::WouldBlock => (),
        Err(error) => return Err(error),
    }
    Ok(())
}
