//! Limits on the hook server's connections, and on how long a hook request may take to arrive: its head, then its body.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderValue, header::CONNECTION};
use axum::middleware::Next;
use axum::response::Response;
use axum::serve::Listener;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Sleep;

/// The most hook connections open at once; a connection beyond it is closed as soon as it is accepted.
pub(crate) const MAX_HOOK_CONNECTIONS: usize = 64;
/// How long a hook connection may take to send the head of its request.
pub(crate) const HOOK_HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a hook body may take to arrive in full.
pub(crate) const HOOK_BODY_TIMEOUT: Duration = Duration::from_secs(10);
/// The largest hook body that is read; a larger one is refused.
pub(crate) const MAX_HOOK_BODY_BYTES: usize = 32 * 1024 * 1024;

/// A listener that bounds how many connections are served at once and how long each may take to send its request head.
pub(crate) struct BoundedListener {
    inner: TcpListener,
    permits: Arc<Semaphore>,
    head_timeout: Duration,
}

impl BoundedListener {
    pub(crate) fn new(listener: TcpListener) -> Self {
        Self::with_limits(listener, MAX_HOOK_CONNECTIONS, HOOK_HEAD_TIMEOUT)
    }

    fn with_limits(listener: TcpListener, connections: usize, head_timeout: Duration) -> Self {
        Self {
            inner: listener,
            permits: Arc::new(Semaphore::new(connections)),
            head_timeout,
        }
    }
}

impl Listener for BoundedListener {
    type Io = HookStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            // The place is taken before the accept, so a connection beyond the limit waits in the kernel's queue.
            let permit = match Arc::clone(&self.permits).acquire_owned().await {
                Ok(permit) => permit,
                Err(error) => {
                    // The semaphore is never closed, so this is not reached; a closed limit must not accept anything.
                    tracing::error!(%error, "the hook connection limit is closed");
                    return std::future::pending().await;
                }
            };
            let (stream, addr) = match self.inner.accept().await {
                Ok(accepted) => accepted,
                Err(error) => {
                    drop(permit);
                    tracing::debug!(%error, "a hook connection was not accepted");
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
            };
            let stream = HookStream {
                stream,
                _permit: permit,
                deadline: Box::pin(tokio::time::sleep(self.head_timeout)),
                matched: 0,
                head_done: false,
            };
            return (stream, addr);
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }
}

/// A hook connection that holds its place until it is dropped and gives up if its request head comes too late.
pub(crate) struct HookStream {
    stream: TcpStream,
    _permit: OwnedSemaphorePermit,
    deadline: Pin<Box<Sleep>>,
    matched: usize,
    head_done: bool,
}

impl AsyncRead for HookStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.head_done && this.deadline.as_mut().poll(cx).is_ready() {
            tracing::warn!(
                "a hook connection did not send its request head in time, so it was closed"
            );
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the hook connection did not send a request head in time",
            )));
        }
        let before = buf.filled().len();
        let result = Pin::new(&mut this.stream).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &result
            && !this.head_done
        {
            this.head_done = head_complete(&mut this.matched, &buf.filled()[before..]);
        }
        result
    }
}

impl AsyncWrite for HookStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

/// Whether `bytes` finish the head of a request: the first empty line.
fn head_complete(matched: &mut usize, bytes: &[u8]) -> bool {
    const END: &[u8] = b"\r\n\r\n";
    for &byte in bytes {
        if byte == END[*matched] {
            *matched += 1;
            if *matched == END.len() {
                return true;
            }
        } else {
            *matched = usize::from(byte == b'\r');
        }
    }
    false
}

/// Ends each hook connection after its response, so the head deadline applies to every request.
pub(crate) async fn close_after_response(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(CONNECTION, HeaderValue::from_static("close"));
    response
}

/// Why a hook body was not taken in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyRefusal {
    /// The body broke off, or it is longer than `MAX_HOOK_BODY_BYTES`.
    Unreadable,
    /// The body did not arrive in full within the time limit.
    Late,
}

/// Reads a hook body in full, within the size limit and within `limit`.
pub(crate) async fn read_hook_body(body: Body, limit: Duration) -> Result<Bytes, BodyRefusal> {
    match tokio::time::timeout(limit, to_bytes(body, MAX_HOOK_BODY_BYTES)).await {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(error)) => {
            tracing::debug!(%error, "a hook body was not read in full");
            Err(BodyRefusal::Unreadable)
        }
        Err(_elapsed) => Err(BodyRefusal::Late),
    }
}

#[cfg(test)]
mod tests;
