//! Limits on the hook server's connections and on how long a connection may take to send its request head.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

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
            let (stream, addr) = match self.inner.accept().await {
                Ok(accepted) => accepted,
                Err(error) => {
                    tracing::debug!(%error, "a hook connection was not accepted");
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
            };
            let Ok(permit) = self.permits.clone().try_acquire_owned() else {
                tracing::warn!(%addr, "a hook connection beyond the limit was closed");
                drop(stream);
                continue;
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

#[cfg(test)]
mod tests;
