//! The pipe from which the agent reads its messages.

use std::collections::VecDeque;
use std::io::{self, ErrorKind};

use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
use tokio::net::unix::pipe::Sender;

/// Writes some of `unread`, unless the agent has ended: then another program that has the same input
/// would get it.
pub async fn write(input: &Sender, unread: &mut VecDeque<u8>, agent: Pid) -> io::Result<()> {
    input.writable().await?;
    if has_ended(agent) {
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

/// Does not take leave of the agent, because the system tells only once how it ended.
fn has_ended(agent: Pid) -> bool {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    !matches!(waitid(WaitId::Pid(agent), options), Ok(None))
}
