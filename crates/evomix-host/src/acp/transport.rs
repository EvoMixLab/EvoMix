use agent_client_protocol::{ByteStreams, ConnectTo, Role};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use crate::acp::outbound_budget::OutboundBudget;

/// Bridges tokio byte streams into the official crate's newline-delimited JSON transport.
pub fn byte_streams<R, W, Target>(incoming: R, outgoing: W) -> impl ConnectTo<Target>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    Target: Role,
{
    ByteStreams::new(outgoing.compat_write(), incoming.compat())
}

/// Like `byte_streams`, but frames written to `outgoing` release their charge in `outbound`, and reading pauses while it is over its cap.
pub(crate) fn budgeted_byte_streams<R, W, Target>(
    incoming: R,
    outgoing: W,
    outbound: OutboundBudget,
) -> impl ConnectTo<Target>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    Target: Role,
{
    ByteStreams::new(
        outbound.meter(outgoing).compat_write(),
        outbound.gate(incoming).compat(),
    )
}
