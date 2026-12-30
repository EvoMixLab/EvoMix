use agent_client_protocol::{ByteStreams, ConnectTo, Role};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use crate::acp::outbound_budget::UpdateBudget;

/// Bridges tokio byte streams into the official crate's newline-delimited JSON transport.
pub fn byte_streams<R, W, Target>(incoming: R, outgoing: W) -> impl ConnectTo<Target>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    Target: Role,
{
    ByteStreams::new(outgoing.compat_write(), incoming.compat())
}

/// Like `byte_streams`, but update frames accepted by `outgoing` return their slots to `budget`.
pub(crate) fn budgeted_byte_streams<R, W, Target>(
    incoming: R,
    outgoing: W,
    budget: UpdateBudget,
) -> impl ConnectTo<Target>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    Target: Role,
{
    ByteStreams::new(budget.meter(outgoing).compat_write(), incoming.compat())
}
