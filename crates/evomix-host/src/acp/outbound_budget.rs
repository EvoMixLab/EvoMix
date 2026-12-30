//! Bounds the bytes of outbound frames that the SDK has accepted but the client has not yet read.
//!
//! Producers charge a frame's encoded size before queueing it, and the writer releases that charge
//! when the frame's newline reaches the client stream. Session updates wait and the incoming stream
//! is not read while the total is at the cap; both use the same test, so they stop at the same point.
//! Frames the SDK writes on its own, such as transport parse errors, are not charged, so their
//! newline releases the oldest charge.

use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Bytes of outbound frames that may be queued before producers wait and reading pauses.
/// A producer is admitted while any room is left, so one frame can take the total past this cap.
pub(crate) const OUTBOUND_BYTE_BUDGET: usize = 8 * 1024 * 1024;

/// Added to a frame's encoded size for its JSON-RPC envelope and newline.
pub(crate) const FRAME_OVERHEAD_BYTES: usize = 128;

/// The estimated bytes one frame takes once written. A value that cannot be encoded costs nothing,
/// because the SDK never writes such a frame.
pub(crate) fn frame_cost<T: Serialize + ?Sized>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(0, |bytes| bytes.len() + FRAME_OVERHEAD_BYTES)
}

/// One budget per connection; clones share the same charges and waiters.
#[derive(Clone)]
pub(crate) struct OutboundBudget {
    shared: Arc<Shared>,
}

struct Shared {
    capacity: usize,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    outstanding: usize,
    /// One entry per charged frame, in charge order; each newline written releases the oldest.
    pending: VecDeque<usize>,
    closed: bool,
    room_waiters: Vec<Waker>,
    reader_waiter: Option<Waker>,
}

impl State {
    fn has_room(&self, capacity: usize) -> bool {
        self.outstanding < capacity
    }

    fn charge(&mut self, cost: usize) {
        // A zero cost marks a frame that cannot be encoded, so it is never written; queueing it
        // would let the next newline release the wrong charge.
        if cost == 0 {
            return;
        }
        self.outstanding = self.outstanding.saturating_add(cost);
        self.pending.push_back(cost);
    }

    /// Takes every waiter so the caller can wake them after releasing the lock.
    fn take_waiters(&mut self) -> Vec<Waker> {
        let mut waiters = std::mem::take(&mut self.room_waiters);
        waiters.extend(self.reader_waiter.take());
        waiters
    }
}

fn wake_all(waiters: Vec<Waker>) {
    for waker in waiters {
        waker.wake();
    }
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
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits while the total is at the cap, then charges `cost`; `None` once the budget has closed.
    pub(crate) async fn reserve(&self, cost: usize) -> Option<()> {
        std::future::poll_fn(|cx| self.poll_reserve(cost, cx)).await
    }

    fn poll_reserve(&self, cost: usize, cx: &mut Context<'_>) -> Poll<Option<()>> {
        let mut state = self.lock();
        if state.closed {
            return Poll::Ready(None);
        }
        if state.has_room(self.shared.capacity) {
            state.charge(cost);
            return Poll::Ready(Some(()));
        }
        if !state
            .room_waiters
            .iter()
            .any(|waker| waker.will_wake(cx.waker()))
        {
            state.room_waiters.push(cx.waker().clone());
        }
        Poll::Pending
    }

    /// Charges a frame without waiting; used for frames that answer requests already read.
    pub(crate) fn charge_now(&self, cost: usize) {
        let mut state = self.lock();
        if !state.closed {
            state.charge(cost);
        }
    }

    /// Ends the budget: waiting producers get `None`, the reader is released, and later charges are ignored.
    pub(crate) fn close(&self) {
        let waiters = {
            let mut state = self.lock();
            state.closed = true;
            state.outstanding = 0;
            state.pending.clear();
            state.take_waiters()
        };
        wake_all(waiters);
    }

    /// Registers `waker` and returns `true` while the reader must wait: the budget has no room left.
    fn park_reader(&self, waker: &Waker) -> bool {
        let mut state = self.lock();
        if state.closed || state.has_room(self.shared.capacity) {
            return false;
        }
        if !state
            .reader_waiter
            .as_ref()
            .is_some_and(|parked| parked.will_wake(waker))
        {
            state.reader_waiter = Some(waker.clone());
        }
        true
    }

    /// Releases the oldest charge for each newline written, then wakes everyone who waited.
    fn release_written(&self, written: &[u8]) {
        let newlines = written.iter().filter(|&&byte| byte == b'\n').count();
        let waiters = {
            let mut state = self.lock();
            let mut released = false;
            for _ in 0..newlines {
                let Some(cost) = state.pending.pop_front() else {
                    break;
                };
                state.outstanding = state.outstanding.saturating_sub(cost);
                released = true;
            }
            if !released {
                return;
            }
            state.take_waiters()
        };
        wake_all(waiters);
    }

    /// Wraps the client's outgoing stream so that each frame it finishes releases its charge.
    pub(crate) fn meter<W: AsyncWrite + Unpin>(&self, inner: W) -> MeteredWriter<W> {
        MeteredWriter {
            inner,
            budget: self.clone(),
        }
    }

    /// Wraps the client's incoming stream so that reading pauses while the budget has no room left.
    pub(crate) fn gate<R: AsyncRead + Unpin>(&self, inner: R) -> GatedReader<R> {
        GatedReader {
            inner,
            budget: self.clone(),
        }
    }

    #[cfg(test)]
    fn outstanding(&self) -> usize {
        self.lock().outstanding
    }
}

/// Releases each frame's charge as its newline is written; closes the budget when the stream fails or ends.
pub(crate) struct MeteredWriter<W> {
    inner: W,
    budget: OutboundBudget,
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
                this.budget.release_written(&buf[..written]);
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

/// A dropped writer can write nothing more, so waiting producers and the reader must not stay parked.
impl<W> Drop for MeteredWriter<W> {
    fn drop(&mut self) {
        self.budget.close();
    }
}

/// Parks reads while the budget has no room left, so no new request is taken until frames drain.
/// A read that was already waiting for data when the budget filled may still complete once.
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
        if this.budget.park_reader(cx.waker()) {
            return Poll::Pending;
        }
        Pin::new(&mut this.inner).poll_read(cx, buf)
    }
}

#[cfg(test)]
mod tests;
