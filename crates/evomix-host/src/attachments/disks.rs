//! The threads that wait for the disks of attachments.

use std::panic::resume_unwind;
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::task::{JoinError, spawn_blocking};
use tokio::time::{Instant, timeout_at};

/// How many threads can wait for disks that do not answer. Everything that reads files needs one of
/// the 512 threads of tokio.
const HANGING: usize = 64;

/// What a disk that does not answer by the deadline means for a path.
pub(super) const LATE: &str = "it did not answer in time";

/// Does work that looks at files. Clones share the threads.
#[derive(Debug, Clone)]
pub(crate) struct Disks {
    pub(crate) threads: Arc<Semaphore>,
}

impl Disks {
    pub fn new() -> Self {
        Self {
            threads: Arc::new(Semaphore::new(HANGING)),
        }
    }

    /// None if a disk does not answer in time. The work then keeps its thread. A deadline that has
    /// already passed starts no work at all.
    pub async fn ask<T: Send + 'static>(
        &self,
        deadline: Instant,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        if Instant::now() >= deadline {
            return None;
        }
        let threads = self.threads.clone();
        let asking = async {
            let thread = threads.acquire_owned().await;
            let work = move || {
                let result = work();
                drop(thread);
                result
            };
            spawn_blocking(work).await
        };
        let finished = timeout_at(deadline, asking).await.ok()?;
        match finished.map_err(JoinError::try_into_panic) {
            Ok(result) => Some(result),
            Err(Ok(panic)) => resume_unwind(panic),
            // Only the end of the program gives such work up.
            Err(Err(_)) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use evomix_protocol::{Attachment, AttachmentKind};
    use tokio::task::yield_now;
    use tokio::time::{advance, pause};

    use super::super::{AttachError, Attachments, Unsendable};
    use super::*;
    use crate::Store;
    use crate::attachments::tests::wait_until;

    type Tried = Result<(), Box<dyn std::error::Error>>;

    const PATIENCE: Duration = Duration::from_secs(2);

    #[tokio::test]
    async fn disks_that_never_answer_leave_threads_for_others() -> Tried {
        let disks = Disks::new();
        let begun = Arc::new(AtomicUsize::new(0));
        let ask = |answer: mpsc::Receiver<()>| {
            let (disks, begun) = (disks.clone(), begun.clone());
            let work = move || {
                begun.fetch_add(1, Ordering::Relaxed);
                let _ = answer.recv();
            };
            tokio::spawn(async move { disks.ask(Instant::now() + PATIENCE, work).await })
        };
        // From here on, only the test moves the clock.
        pause();
        let mut hanging = Vec::new();
        for count in 1..=64 {
            let (disk, answer) = mpsc::channel();
            hanging.push(disk);
            let asked = ask(answer);
            wait_until("the disk has begun", || {
                begun.load(Ordering::Relaxed) >= count
            })
            .await;
            advance(PATIENCE + Duration::from_millis(1)).await;
            assert_eq!(asked.await?, None);
        }

        let (_, answers_at_once) = mpsc::channel();
        let next = ask(answers_at_once);
        // Whatever can go on does so in this time, which is not that of the clock.
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(1));
            yield_now().await;
        }
        assert!(!next.is_finished());
        advance(PATIENCE + Duration::from_millis(1)).await;
        assert_eq!(next.await?, None);
        assert_eq!(begun.load(Ordering::Relaxed), 64);

        drop(hanging);
        let (_, answers_at_once) = mpsc::channel();
        assert_eq!(ask(answers_at_once).await?, Some(()));
        Ok(())
    }

    #[tokio::test]
    async fn adding_and_sending_share_the_threads() -> Tried {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        let attachments = Attachments::open(&store).await?;
        let work = [Attachment {
            id: "a".to_owned(),
            kind: AttachmentKind::Folder,
            name: "work".to_owned(),
            path: Some(folder.path().display().to_string()),
            size: None,
            modified: None,
            copy: None,
        }];
        let all = attachments.disks.threads.clone();
        let all = all.acquire_many_owned(64).await?;
        pause();

        let sent = attachments.files().are_there(&work).await;
        let added = attachments.read(|| Ok(())).await;

        let is_slow = matches!(
            sent,
            Err(Unsendable::One {
                reason: AttachError::Slow,
                ..
            })
        );
        assert!(is_slow, "{sent:?}");
        assert!(matches!(added, Err(AttachError::Slow)), "{added:?}");
        drop(all);
        attachments.read(|| Ok(())).await?;
        assert!(attachments.files().are_there(&work).await.is_ok());
        Ok(())
    }

    #[tokio::test]
    async fn a_panic_goes_on_in_the_caller() {
        let deadline = Instant::now() + PATIENCE;
        let asked = async move { Disks::new().ask(deadline, || panic!("on purpose")).await };

        let result: Result<Option<()>, JoinError> = tokio::spawn(asked).await;

        assert!(result.is_err_and(|error| error.is_panic()));
    }

    #[tokio::test]
    async fn a_deadline_that_has_passed_starts_no_work() {
        let disks = Disks::new();
        let (release, wait) = mpsc::channel::<()>();
        let work = move || {
            let _ = wait.recv();
        };
        assert_eq!(disks.ask(Instant::now(), work).await, None);
        // Work that had started would hold its thread until the release, so a thread in use shows here.
        assert_eq!(disks.threads.available_permits(), HANGING);
        drop(release);
    }
}
