//! The budget counts bytes when the SDK's writer accepts them, so replies the SDK writes itself are charged too.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::acp::notice_tasks::NoticeTasks;

/// Bytes that may be queued for the client before producers wait and reading pauses.
/// A producer is admitted while any room is left, so one frame can take the total past this cap.
pub(crate) const OUTBOUND_BYTE_BUDGET: usize = 8 * 1024 * 1024;

/// One budget per connection; clones share the queue and the tasks waiting on it.
#[derive(Clone)]
pub(crate) struct OutboundBudget {
    shared: Arc<Shared>,
}

struct Shared {
    capacity: usize,
    state: Mutex<State>,
    /// Notices still on their way to the client, which the end of the connection waits for.
    notices: NoticeTasks,
}

#[derive(Default)]
struct State {
    /// Bytes the writer has accepted and the client stream has not yet taken.
    queued: usize,
    /// Every byte the writer has accepted; a producer compares it before and after queueing a frame.
    accepted: u64,
    closed: bool,
    /// Feeds the task that writes to the client; dropping it lets that task finish what it holds.
    sender: Option<UnboundedSender<Vec<u8>>>,
    /// Tasks waiting for room, for bytes to be accepted, or for the budget to close.
    waiters: Vec<Waker>,
}

impl State {
    fn register(&mut self, waker: &Waker) {
        if !self.waiters.iter().any(|parked| parked.will_wake(waker)) {
            self.waiters.push(waker.clone());
        }
    }

    fn take_waiters(&mut self) -> Vec<Waker> {
        std::mem::take(&mut self.waiters)
    }
}

fn wake_all(waiters: Vec<Waker>) {
    for waker in waiters {
        waker.wake();
    }
}

fn broken_pipe() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the client connection is closed")
}

impl OutboundBudget {
    pub(crate) fn new() -> Self {
        Self::with_capacity(OUTBOUND_BYTE_BUDGET)
    }

    fn with_capacity(capacity: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                capacity,
                state: Mutex::new(State::default()),
                notices: NoticeTasks::default(),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the task that writes accepted bytes to `outgoing`, and returns the writer the SDK uses.
    pub(crate) fn start_writer<W>(&self, outgoing: W) -> (OutboundWriter, JoinHandle<()>)
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.lock().sender = Some(sender);
        let handle = tokio::spawn(write_queued(outgoing, receiver, self.clone()));
        (
            OutboundWriter {
                budget: self.clone(),
            },
            handle,
        )
    }

    /// Waits until the queue has room, or returns `false` once the budget has closed.
    pub(crate) async fn wait_for_room(&self) -> bool {
        std::future::poll_fn(|cx| self.poll_room(cx)).await
    }

    /// Resolves once the budget has closed, which happens when the client connection ends.
    pub(crate) async fn closed(&self) {
        std::future::poll_fn(|cx| {
            let mut state = self.lock();
            if state.closed {
                return Poll::Ready(());
            }
            state.register(cx.waker());
            Poll::Pending
        })
        .await
    }

    /// Ready with `true` when a producer may queue, `false` once closed; pending while the queue is full.
    fn poll_room(&self, cx: &mut Context<'_>) -> Poll<bool> {
        let mut state = self.lock();
        if state.closed {
            return Poll::Ready(false);
        }
        if state.queued < self.shared.capacity {
            return Poll::Ready(true);
        }
        state.register(cx.waker());
        Poll::Pending
    }

    /// Number of bytes accepted so far. A producer reads it before queueing a frame.
    pub(crate) fn accepted(&self) -> u64 {
        self.lock().accepted
    }

    /// Waits until the writer has accepted bytes beyond `mark`; `false` if the budget closed first.
    pub(crate) async fn wait_past(&self, mark: u64) -> bool {
        std::future::poll_fn(|cx| self.poll_past(mark, cx)).await
    }

    fn poll_past(&self, mark: u64, cx: &mut Context<'_>) -> Poll<bool> {
        let mut state = self.lock();
        if state.accepted > mark {
            return Poll::Ready(true);
        }
        if state.closed {
            return Poll::Ready(false);
        }
        state.register(cx.waker());
        Poll::Pending
    }

    /// Accepts as many bytes as the room allows; the queued copy is released when the client takes it.
    fn poll_accept(&self, bytes: &[u8], cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let mut state = self.lock();
        let room = self.shared.capacity.saturating_sub(state.queued);
        if room == 0 {
            state.register(cx.waker());
            return Poll::Pending;
        }
        let count = room.min(bytes.len());
        let sent = state
            .sender
            .as_ref()
            .is_some_and(|sender| sender.send(bytes[..count].to_vec()).is_ok());
        if !sent {
            drop(state);
            self.close();
            return Poll::Ready(Err(broken_pipe()));
        }
        state.queued += count;
        state.accepted += count as u64;
        let waiters = state.take_waiters();
        drop(state);
        wake_all(waiters);
        Poll::Ready(Ok(count))
    }

    /// Releases bytes the client stream has taken, then wakes everyone waiting.
    fn release(&self, bytes: usize) {
        let waiters = {
            let mut state = self.lock();
            state.queued = state.queued.saturating_sub(bytes);
            state.take_waiters()
        };
        wake_all(waiters);
    }

    /// Ends new work; bytes already accepted still go out.
    pub(crate) fn close(&self) {
        let waiters = {
            let mut state = self.lock();
            state.closed = true;
            state.take_waiters()
        };
        wake_all(waiters);
    }

    /// Keeps a task that sends a notice, so that the end of the connection can wait for it.
    pub(crate) fn track_notice(&self, task: JoinHandle<()>) {
        self.shared.notices.track(task);
    }

    /// Waits at most `limit` for the notices still on their way, as a connection that ends does before it closes.
    pub(crate) async fn settle_notices(&self, limit: Duration) {
        self.shared.notices.settle(limit).await;
    }

    /// Closes the budget, then waits up to `deadline` for the writer to deliver what it holds.
    /// A writer still blocked at the deadline is aborted, so a client that never reads cannot hold the connection open.
    pub(crate) async fn finish_writer(&self, mut writer: JoinHandle<()>, deadline: Duration) {
        let waiters = {
            let mut state = self.lock();
            state.closed = true;
            state.sender = None;
            state.take_waiters()
        };
        wake_all(waiters);
        match tokio::time::timeout(deadline, &mut writer).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::error!(%error, "the output writer stopped abnormally"),
            Err(_) => {
                writer.abort();
                tracing::warn!(
                    "the client did not take the queued output before the close deadline"
                );
            }
        }
    }

    /// Wraps the client's incoming stream so that reading pauses while the queue is at its cap.
    pub(crate) fn gate<R: AsyncRead + Unpin>(&self, inner: R) -> GatedReader<R> {
        GatedReader {
            inner,
            budget: self.clone(),
        }
    }
}

/// Writes each accepted chunk to the client, and releases it only after the client stream has taken it.
async fn write_queued<W>(
    mut outgoing: W,
    mut receiver: UnboundedReceiver<Vec<u8>>,
    budget: OutboundBudget,
) where
    W: AsyncWrite + Unpin,
{
    while let Some(bytes) = receiver.recv().await {
        let result = write_chunk(&mut outgoing, &bytes).await;
        budget.release(bytes.len());
        if let Err(error) = result {
            tracing::debug!(%error, "the client stopped taking output");
            budget.close();
            return;
        }
    }
    if let Err(error) = outgoing.shutdown().await {
        tracing::debug!(%error, "the client output did not shut down cleanly");
    }
}

async fn write_chunk<W: AsyncWrite + Unpin>(outgoing: &mut W, bytes: &[u8]) -> io::Result<()> {
    outgoing.write_all(bytes).await?;
    outgoing.flush().await
}

/// The byte sink the SDK writes to. Accepted bytes count against the budget until the client takes them.
pub(crate) struct OutboundWriter {
    budget: OutboundBudget,
}

impl AsyncWrite for OutboundWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        self.get_mut().budget.poll_accept(buf, cx)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().budget.close();
        Poll::Ready(Ok(()))
    }
}

/// A dropped writer accepts nothing more, so waiting producers and the reader must not stay parked.
impl Drop for OutboundWriter {
    fn drop(&mut self) {
        self.budget.close();
    }
}

/// Parks reads while the queue is at its cap, so no new request is taken until output drains.
pub(crate) struct GatedReader<R> {
    inner: R,
    budget: OutboundBudget,
}

impl<R: AsyncRead + Unpin> AsyncRead for GatedReader<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.budget.poll_room(cx).is_pending() {
            return Poll::Pending;
        }
        Pin::new(&mut this.inner).poll_read(cx, buf)
    }
}

#[cfg(test)]
mod tests;
