use std::any::Any;
use std::panic::resume_unwind;

use nsh_core::prelude::background;
use tokio::task::AbortHandle;

use crate::problem::{Problem, ProblemCode};

/// Does work on the background threads, so that the screens go on meanwhile. The work ends early
/// when nobody waits for it any more.
pub async fn in_background<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> T {
    let result = joined(work).await;
    result.unwrap_or_else(|panic| resume_unwind(panic))
}

/// Does work that can fail on the background threads. A panic becomes a problem too, so that no
/// screen waits for an answer that never comes.
pub async fn attempt<T, E>(
    work: impl Future<Output = Result<T, E>> + Send + 'static,
) -> Result<T, Problem>
where
    T: Send + 'static,
    E: Into<Problem> + Send + 'static,
{
    joined(work).await.map_or_else(
        |_| {
            let reason = "This is a mistake in EvoMix. Its log says more.".to_owned();
            Err(Problem::new(ProblemCode::Database, None, Some(reason)))
        },
        |result| result.map_err(Into::into),
    )
}

/// Fails with what the work has panicked with.
async fn joined<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> Result<T, Box<dyn Any + Send>> {
    let task = background(work);
    let _given_up = AbortOnDrop(task.abort_handle());
    match task.await {
        Ok(result) => Ok(result),
        Err(error) => match error.try_into_panic() {
            Ok(panic) => Err(panic),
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

#[cfg(test)]
mod tests {
    use super::*;

    async fn make_a_mistake() -> Result<(), Problem> {
        panic!("a mistake")
    }

    #[tokio::test]
    async fn a_mistake_becomes_a_problem() {
        let problem = attempt(make_a_mistake()).await.err();

        let reason = "This is a mistake in EvoMix. Its log says more.".to_owned();
        let expected = Problem::new(ProblemCode::Database, None, Some(reason));
        assert_eq!(problem, Some(expected));
    }
}
