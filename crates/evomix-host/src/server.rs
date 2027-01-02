//! An agent that runs as a server in this process, on a task of its own. Its two ends are those of a
//! program: lines come in on one and go out on the other.

use std::future::Future;
use std::io;
use std::pin::Pin;

use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf, pipe};
use tokio::task::JoinHandle;

use crate::AgentKind;
use crate::running::Over;

/// A server as the caller passes it on. It gets the end of its input and the end of its output, and
/// the future that it returns is over when the server is.
pub type Serve = Box<
    dyn FnOnce(
            OwnedReadHalf,
            pipe::Sender,
        ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>
        + Send,
>;

/// A server that runs on a task of its own.
pub struct Server {
    task: JoinHandle<Result<(), String>>,
}

impl Server {
    /// Starts the server, and returns the host's ends of its input and its output. The server reads
    /// its input until the host lets go of it.
    pub fn start(serve: Serve) -> io::Result<(Self, OwnedWriteHalf, pipe::Receiver)> {
        let (host, server) = UnixStream::pair()?;
        let (outgoing, output) = pipe::pipe()?;
        let (_, input) = host.into_split();
        let (incoming, _) = server.into_split();
        // Called on the task, so that a panic of the server does not end the conversation.
        let task = tokio::spawn(async move { serve(incoming, outgoing).await });
        Ok((Self { task }, input, output))
    }

    /// Waits until the server is over, and says how it ended.
    pub async fn stop(self, agent: AgentKind) -> Over {
        let name = agent.name();
        let (clean, status) = match self.task.await {
            Ok(Ok(())) => (true, format!("{name} has ended.")),
            Ok(Err(reason)) => (false, reason),
            Err(error) if error.is_panic() => (
                false,
                format!(
                    "EvoMix has made a mistake, and {name} has ended.\nSend a message to start {name} again."
                ),
            ),
            Err(error) => (false, error.to_string()),
        };
        Over {
            clean,
            may_be_left: !clean,
            status,
            errors: String::new(),
        }
    }
}
