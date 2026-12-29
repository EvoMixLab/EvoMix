//! Bounds how many `session/update` frames may wait inside the ACP connection's outbound queue.
//!
//! The SDK queues outgoing frames without limit, so the forwarder takes one slot per update and
//! the transport gives it back once the client stream has accepted that frame's bytes.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use tokio::io::AsyncWrite;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Every update frame starts with this text: the SDK writes `jsonrpc` first, then `method`.
const UPDATE_FRAME_PREFIX: &[u8] = br#"{"jsonrpc":"2.0","method":"session/update""#;

#[derive(Clone)]
pub(crate) struct UpdateBudget {
    slots: Arc<Semaphore>,
}

impl UpdateBudget {
    pub(crate) fn new(frames: usize) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(frames.max(1))),
        }
    }

    /// Waits for a free slot; `None` once the transport has closed.
    pub(crate) async fn reserve(&self) -> Option<OwnedSemaphorePermit> {
        self.slots.clone().acquire_owned().await.ok()
    }

    pub(crate) fn close(&self) {
        self.slots.close();
    }

    /// Wraps the outgoing byte stream so that accepted update frames return their slots.
    pub(crate) fn meter<W: AsyncWrite + Unpin>(&self, inner: W) -> MeteredWriter<W> {
        MeteredWriter {
            inner,
            budget: self.clone(),
            frame: FrameScan::new(),
        }
    }
}

pub(crate) struct MeteredWriter<W> {
    inner: W,
    budget: UpdateBudget,
    frame: FrameScan,
}

impl<W: AsyncWrite + Unpin> AsyncWrite for MeteredWriter<W> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Ready(Ok(written)) => {
                let ended = this.frame.update_frames_ended(&buf[..written]);
                if ended > 0 {
                    this.budget.slots.add_permits(ended);
                }
                Poll::Ready(Ok(written))
            }
            Poll::Ready(Err(error)) => {
                this.budget.close();
                Poll::Ready(Err(error))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        this.budget.close();
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

/// Follows frame boundaries across partial writes; a frame counts when it starts with the update prefix.
struct FrameScan {
    offset: usize,
    matches_prefix: bool,
}

impl FrameScan {
    fn new() -> Self {
        Self {
            offset: 0,
            matches_prefix: true,
        }
    }

    /// Returns how many update frames end inside `bytes`, continuing from earlier writes.
    fn update_frames_ended(&mut self, bytes: &[u8]) -> usize {
        let mut ended = 0;
        for &byte in bytes {
            if byte == b'\n' {
                if self.matches_prefix && self.offset >= UPDATE_FRAME_PREFIX.len() {
                    ended += 1;
                }
                self.offset = 0;
                self.matches_prefix = true;
                continue;
            }
            if self.offset < UPDATE_FRAME_PREFIX.len() && UPDATE_FRAME_PREFIX[self.offset] != byte {
                self.matches_prefix = false;
            }
            self.offset = self.offset.saturating_add(1);
        }
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::FrameScan;

    #[test]
    fn an_update_frame_counts_once_its_newline_arrives() {
        let mut scan = FrameScan::new();
        let frame = br#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#;
        assert_eq!(scan.update_frames_ended(frame), 0);
        assert_eq!(scan.update_frames_ended(b"\n"), 1);
    }

    #[test]
    fn a_frame_split_across_writes_counts_exactly_once() {
        let mut scan = FrameScan::new();
        let framed = b"{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{}}\n";
        let total: usize = framed
            .chunks(3)
            .map(|chunk| scan.update_frames_ended(chunk))
            .sum();
        assert_eq!(total, 1);
    }

    #[test]
    fn other_frames_never_return_a_slot() {
        let mut scan = FrameScan::new();
        let request = b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"session/request_permission\"}\n";
        let response = b"{\"jsonrpc\":\"2.0\",\"id\":8,\"result\":{}}\n";
        assert_eq!(scan.update_frames_ended(request), 0);
        assert_eq!(scan.update_frames_ended(response), 0);
    }
}
