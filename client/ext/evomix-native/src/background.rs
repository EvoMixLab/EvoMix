use std::panic::resume_unwind;

use nsh_core::prelude::background;
use tokio::task::AbortHandle;

/// Does work on the background threads, so that the screens go on meanwhile. The work ends early
/// when nobody waits for it any more.
pub async fn in_background<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> T {
    let task = background(work);
    let _given_up = AbortOnDrop(task.abort_handle());
    match task.await {
        Ok(result) => result,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => resume_unwind(panic),
            // Only the guard above ends a task early, and then nobody is here.
            Err(_) => std::future::pending().await,
        },
    }
}

struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
