//! The tasks that send notices to one client, which the end of its connection waits for.

use std::sync::Mutex;
use std::time::Duration;

use tokio::task::JoinHandle;

use crate::acp::session_entry::lock;

/// Notices that are on their way to the client. A connection that ends waits for them, but not for long.
#[derive(Default)]
pub(crate) struct NoticeTasks {
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl NoticeTasks {
    /// Keeps a task until it has ended, so that the connection can wait for it.
    pub(crate) fn track(&self, task: JoinHandle<()>) {
        let mut tasks = lock(&self.tasks);
        tasks.retain(|running| !running.is_finished());
        tasks.push(task);
    }

    /// Waits for the tracked tasks for at most `limit`. A task that is still running then ends on its own.
    pub(crate) async fn settle(&self, limit: Duration) {
        let tasks = std::mem::take(&mut *lock(&self.tasks));
        let all = async {
            for task in tasks {
                if let Err(error) = task.await {
                    tracing::warn!(%error, "notice task failed");
                }
            }
        };
        if tokio::time::timeout(limit, all).await.is_err() {
            tracing::warn!("notices were still waiting when the connection ended");
        }
    }
}
