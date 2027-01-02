//! The terminal, the process and the tasks that keep one Claude Code session alive.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::error::Elapsed;

use crate::acp::driver::DriverError;
use crate::claude_code::failure;
use crate::claude_code::launch::{self, OutputTail, Running};
use crate::claude_code::state::Shared;
use crate::process::{End, Process};
use crate::pty::Pty;

/// How long the supervisor has to end Claude Code before a close reports that it may still run.
pub(crate) const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What keeps Claude Code alive: the supervisor that watches its process, its terminal and the
/// tasks that serve it.
pub(crate) struct Runtime {
    /// Tells the supervisor to end Claude Code.
    stop: watch::Sender<bool>,
    outcome: Arc<Mutex<Option<Result<(), DriverError>>>>,
    _pty: Arc<Pty>,
    done_watch: watch::Receiver<bool>,
}

impl Runtime {
    pub(crate) fn new(
        process: Process,
        running: Running,
        tasks: Vec<JoinHandle<()>>,
        program_end: oneshot::Sender<()>,
    ) -> Self {
        let (stop_tx, stop_rx) = watch::channel(false);
        let (done, done_watch) = watch::channel(false);
        let outcome = Arc::new(Mutex::new(None));
        let supervised = Supervised {
            process,
            shared: running.shared,
            output: running.output,
            hook_task: running.hook_task,
            tasks: Arc::new(Mutex::new(tasks)),
            outcome: outcome.clone(),
            done,
            _program_end: program_end,
        };
        tokio::spawn(supervised.run(stop_rx));
        Self {
            stop: stop_tx,
            outcome,
            _pty: running.pty,
            done_watch,
        }
    }

    /// Asks the supervisor to end Claude Code; the watch turns true when it is gone.
    pub(crate) fn begin_teardown(self: &Arc<Self>) -> watch::Receiver<bool> {
        let _ = self.stop.send(true);
        self.done_watch.clone()
    }

    /// A watch that turns true when Claude Code is gone.
    pub(crate) fn done(&self) -> watch::Receiver<bool> {
        self.done_watch.clone()
    }

    /// Ends the runtime and waits until the agent and everything it started are gone, or says why
    /// that did not work.
    pub(crate) async fn close(self: &Arc<Self>) -> Result<(), DriverError> {
        let mut done = self.begin_teardown();
        let _ = done.wait_for(|finished| *finished).await;
        lock(&self.outcome).clone().unwrap_or(Ok(()))
    }
}

/// Watches Claude Code until it ends by itself or a close is asked for, then removes what it
/// started.
struct Supervised {
    process: Process,
    shared: Arc<Shared>,
    output: Arc<Mutex<OutputTail>>,
    hook_task: JoinHandle<()>,
    tasks: Arc<Mutex<Vec<JoinHandle<()>>>>,
    outcome: Arc<Mutex<Option<Result<(), DriverError>>>>,
    done: watch::Sender<bool>,
    /// Held until the supervisor ends, which is after Claude Code has stopped.
    _program_end: oneshot::Sender<()>,
}

impl Supervised {
    async fn run(mut self, mut stop: watch::Receiver<bool>) {
        let requested = tokio::select! {
            () = self.process.ended() => false,
            _ = stop.wait_for(|asked| *asked) => true,
        };
        let result = tokio::time::timeout(CLOSE_TIMEOUT, self.process.stop()).await;
        if !requested {
            let detail = ended_detail(&result, &launch::text_of(&self.output));
            self.shared.announce_end(detail.clone());
            // The hook consumer drains what was queued before the end and ends the session;
            // if it has stopped already, that is done here.
            let _ = (&mut self.hook_task).await;
            if !self.shared.is_ended() {
                self.shared.agent_ended(detail).await;
            }
        }
        *lock(&self.outcome) = Some(close_outcome(result));
        for task in lock(&self.tasks).drain(..) {
            task.abort();
        }
        self.hook_task.abort();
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

/// Says how Claude Code ended, with the last text its terminal showed.
fn ended_detail(result: &Result<io::Result<End>, Elapsed>, output: &str) -> String {
    let how = match result {
        Ok(Ok(end)) => format!("Claude Code ended ({})", end.status),
        Ok(Err(error)) => format!("Claude Code ended and could not be removed cleanly: {error}"),
        Err(_) => format!(
            "Claude Code ended and was not removed within {} seconds",
            CLOSE_TIMEOUT.as_secs()
        ),
    };
    if output.is_empty() {
        how
    } else {
        format!("{how}: {output}")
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
            by_itself: true,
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

    #[test]
    fn claude_ending_by_itself_names_its_status_and_the_last_text() {
        let result = Ok(Ok(End {
            status: ExitStatus::from_raw(3 << 8),
            by_itself: true,
        }));
        assert_eq!(
            ended_detail(&result, "fake stopped"),
            "Claude Code ended (exit status: 3): fake stopped"
        );
        assert_eq!(
            ended_detail(&result, ""),
            "Claude Code ended (exit status: 3)"
        );
    }
}
