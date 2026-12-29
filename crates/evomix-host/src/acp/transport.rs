use agent_client_protocol::{ByteStreams, ConnectTo, Role};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

/// Bridges tokio byte streams into the official crate's newline-delimited JSON transport.
pub fn byte_streams<R, W, Target>(incoming: R, outgoing: W) -> impl ConnectTo<Target>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    Target: Role,
{
    ByteStreams::new(outgoing.compat_write(), incoming.compat())
}
