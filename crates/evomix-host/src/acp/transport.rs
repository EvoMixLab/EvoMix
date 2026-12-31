use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use agent_client_protocol::{ByteStreams, ConnectTo, Role};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use crate::acp::outbound_budget::{OutboundBudget, OutboundWriter};

/// Longest request line the server reads; a longer line ends the connection with an error.
const MAX_INBOUND_LINE_BYTES: usize = 64 * 1024 * 1024;

/// Bridges tokio byte streams into the official crate's newline-delimited JSON transport.
pub fn byte_streams<R, W, Target>(incoming: R, outgoing: W) -> impl ConnectTo<Target>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    Target: Role,
{
    ByteStreams::new(outgoing.compat_write(), incoming.compat())
}

/// Like `byte_streams`, but the output goes through `outgoing`, which counts it against `outbound`,
/// and reading pauses while `outbound` is at its cap.
pub(crate) fn budgeted_byte_streams<R, Target>(
    incoming: R,
    outgoing: OutboundWriter,
    outbound: OutboundBudget,
) -> impl ConnectTo<Target>
where
    R: AsyncRead + Unpin + Send + 'static,
    Target: Role,
{
    let gated = LineLimit::new(outbound.gate(incoming), MAX_INBOUND_LINE_BYTES);
    ByteStreams::new(outgoing.compat_write(), gated.compat())
}

/// Fails a read once one line has grown past `limit` bytes, so one endless line cannot grow memory without bound.
pub(crate) struct LineLimit<R> {
    inner: R,
    limit: usize,
    /// Bytes read since the last newline.
    run: usize,
}

impl<R> LineLimit<R> {
    pub(crate) fn new(inner: R, limit: usize) -> Self {
        Self {
            inner,
            limit,
            run: 0,
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for LineLimit<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        ready!(Pin::new(&mut this.inner).poll_read(cx, buf))?;
        let mut run = this.run;
        for byte in &buf.filled()[before..] {
            if *byte == b'\n' {
                run = 0;
            } else {
                run += 1;
                if run > this.limit {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "a request line is longer than the server reads",
                    )));
                }
            }
        }
        this.run = run;
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests;
