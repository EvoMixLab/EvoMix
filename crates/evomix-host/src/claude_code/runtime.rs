//! The terminal, the process and the tasks that keep one Claude Code session alive.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::error::Elapsed;

use crate::acp::driver::DriverError;
use crate::claude_code::failure;
use crate::process::{End, Process};
use crate::pty::Pty;

/// How long the supervisor has to end Claude Code before a close reports that it may still run.
pub(crate) const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What keeps Claude Code alive: the supervised process, its terminal and the tasks that serve it.
pub(crate) struct Runtime {
    process: Mutex<Option<Process>>,
    _pty: Arc<Pty>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    teardown_started: AtomicBool,
    outcome: Mutex<Option<Result<(), DriverError>>>,
    done: watch::Sender<bool>,
    done_watch: watch::Receiver<bool>,
}

impl Runtime {
    pub(crate) fn new(process: Process, tasks: Vec<JoinHandle<()>>, pty: Arc<Pty>) -> Self {
        let (done, done_watch) = watch::channel(false);
        Self {
            process: Mutex::new(Some(process)),
            _pty: pty,
            tasks: Mutex::new(tasks),
            teardown_started: AtomicBool::new(false),
            outcome: Mutex::new(None),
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

    /// Ends the runtime and waits until the agent and everything it started are gone, or says why
    /// that did not work.
    pub(crate) async fn close(self: &Arc<Self>) -> Result<(), DriverError> {
        let mut done = self.begin_teardown();
        let _ = done.wait_for(|finished| *finished).await;
        lock(&self.outcome).clone().unwrap_or(Ok(()))
    }

    /// Ends the agent and everything it started, then stops the tasks.
    async fn teardown(self: Arc<Self>) {
        let process = lock(&self.process).take();
        let outcome = match process {
            Some(process) => {
                close_outcome(tokio::time::timeout(CLOSE_TIMEOUT, process.stop()).await)
            }
            None => Ok(()),
        };
        *lock(&self.outcome) = Some(outcome);
        for task in lock(&self.tasks).drain(..) {
            task.abort();
        }
        let _ = self.done.send(true);
    }
}

/// What the supervisor said when it ended Claude Code: how it ended, or why it did not.
pub(crate) fn close_end(outcome: Result<io::Result<End>, Elapsed>) -> Result<End, DriverError> {
    match outcome {
        Ok(Ok(end)) => Ok(end),
        Ok(Err(error)) => Err(failure(
            "close_failed",
            format!("Claude Code did not end cleanly: {error}"),
        )),
        Err(_elapsed) => Err(failure(
            "close_failed",
            format!(
                "Claude Code did not end within {} seconds; some of its programs may still be running",
                CLOSE_TIMEOUT.as_secs()
            ),
        )),
    }
}

/// What the supervisor said when it ended Claude Code, as the result of a close.
fn close_outcome(outcome: Result<io::Result<End>, Elapsed>) -> Result<(), DriverError> {
    close_end(outcome).map(|_end| ())
}

/// Ends the runtime when the last owner drops without closing it.
impl Drop for Runtime {
    fn drop(&mut self) {
        if !*self.teardown_started.get_mut() {
            drop(self.process.get_mut().ok().and_then(Option::take));
            if let Ok(tasks) = self.tasks.get_mut() {
                for task in tasks.drain(..) {
                    task.abort();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use super::*;

    fn ended() -> End {
        End {
            status: ExitStatus::from_raw(0),
            by_itself: false,
        }
    }

    #[test]
    fn a_close_that_removed_claude_succeeds() {
        assert_eq!(close_outcome(Ok(Ok(ended()))), Ok(()));
    }

    #[test]
    fn a_close_whose_supervisor_reported_problems_names_the_reason() {
        let error = io::Error::other("some programs that the agent started may still be running");
        let Err(problem) = close_outcome(Ok(Err(error))) else {
            panic!("a close the supervisor did not finish cleanly must fail");
        };
        assert_eq!(problem.hook_kind.as_deref(), Some("close_failed"));
        assert!(
            problem.message.contains("may still be running"),
            "{problem:?}"
        );
    }

    #[tokio::test]
    async fn a_close_the_supervisor_does_not_answer_reports_that_claude_may_still_run() {
        let elapsed = match tokio::time::timeout(Duration::ZERO, std::future::pending::<()>()).await
        {
            Err(elapsed) => elapsed,
            Ok(()) => panic!("the timeout must elapse"),
        };
        let Err(problem) = close_outcome(Err(elapsed)) else {
            panic!("a close the supervisor did not answer must fail");
        };
        assert_eq!(problem.hook_kind.as_deref(), Some("close_failed"));
        assert!(problem.message.contains("10 seconds"), "{problem:?}");
        assert!(
            problem.message.contains("may still be running"),
            "{problem:?}"
        );
    }
}
