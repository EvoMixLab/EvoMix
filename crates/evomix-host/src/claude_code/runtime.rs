//! The terminal, the process and the tasks that keep one Claude Code session alive.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::acp::driver::DriverError;
use crate::process::Process;
use crate::pty::Pty;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What keeps Claude Code alive: the supervised process, its terminal and the tasks that serve it.
pub(crate) struct Runtime {
    process: Mutex<Option<Process>>,
    /// Closing the socket to the watcher asks it to hang up the agent.
    stop: Mutex<Option<OwnedWriteHalf>>,
    _pty: Arc<Pty>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    teardown_started: AtomicBool,
    done: watch::Sender<bool>,
    done_watch: watch::Receiver<bool>,
}

impl Runtime {
    pub(crate) fn new(
        process: Process,
        stop: Option<OwnedWriteHalf>,
        tasks: Vec<JoinHandle<()>>,
        pty: Arc<Pty>,
    ) -> Self {
        let (done, done_watch) = watch::channel(false);
        Self {
            process: Mutex::new(Some(process)),
            stop: Mutex::new(stop),
            _pty: pty,
            tasks: Mutex::new(tasks),
            teardown_started: AtomicBool::new(false),
            done,
            done_watch,
        }
    }

    /// Starts ending the runtime once; the watch turns true when the watcher has removed the agent.
    pub(crate) fn begin_teardown(self: &Arc<Self>) -> watch::Receiver<bool> {
        if !self.teardown_started.swap(true, Ordering::SeqCst) {
            match tokio::runtime::Handle::try_current() {
                Ok(handle) => {
                    let runtime = self.clone();
                    handle.spawn(async move { runtime.teardown().await });
                }
                Err(_) => {
                    self.teardown_started.store(false, Ordering::SeqCst);
                }
            }
        }
        self.done_watch.clone()
    }

    /// Ends the runtime and waits until the agent and everything it started are gone.
    pub(crate) async fn close(self: &Arc<Self>) -> Result<(), DriverError> {
        let mut done = self.begin_teardown();
        let _ = done.wait_for(|finished| *finished).await;
        Ok(())
    }

    /// Closes the socket to the watcher, keeps reading the terminal until its last report, then stops the tasks.
    async fn teardown(self: Arc<Self>) {
        drop(lock(&self.stop).take());
        let process = lock(&self.process).take();
        if let Some(process) = process
            && let Err(error) = process.stop().await
        {
            tracing::warn!(%error, "claude did not end cleanly");
        }
        for task in lock(&self.tasks).drain(..) {
            task.abort();
        }
        let _ = self.done.send(true);
    }
}

/// Ends the runtime when the last owner drops without closing it.
impl Drop for Runtime {
    fn drop(&mut self) {
        if !*self.teardown_started.get_mut() {
            drop(self.stop.get_mut().ok().and_then(Option::take));
            drop(self.process.get_mut().ok().and_then(Option::take));
            if let Ok(tasks) = self.tasks.get_mut() {
                for task in tasks.drain(..) {
                    task.abort();
                }
            }
        }
    }
}
