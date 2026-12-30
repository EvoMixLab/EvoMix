//! What people add to messages. A picture, and whatever has no file of its own, is copied into a
//! folder next to the database.

mod convert;
mod error;
mod format;
mod name;
mod remove;
mod take;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use evomix_protocol::Attachment;
use tokio::fs::{DirBuilder, canonicalize};
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::{Store, StoreError};
use convert::{SIPS, convert};
pub use error::AttachError;
use remove::Leftovers;
use take::{Taken, take};

/// How many files are read at a time.
const READERS: usize = 4;

/// How many pictures are converted at a time.
const CONVERTERS: usize = 2;

/// How long it may take to read or to convert one.
const PATIENCE: Duration = Duration::from_secs(30);

/// What a person adds to a message.
#[derive(Clone)]
pub enum Source {
    /// A file or a folder.
    Path(PathBuf),
    /// Something without a file of its own, such as a picture from the clipboard.
    Data { name: String, bytes: Vec<u8> },
}

/// The records of what people have added, and the folder with the copies. Clones share them.
#[derive(Clone)]
pub(crate) struct Attachments {
    store: Store,
    folder: Arc<Path>,
    leftovers: Arc<Leftovers>,
    readers: Arc<Semaphore>,
    converters: Arc<Semaphore>,
}

impl Attachments {
    /// Creates the folder if there is none. What earlier hosts have left in it stays for now.
    pub async fn open(store: &Store) -> Result<Self, StoreError> {
        // The database can be opened through a symbolic link, and the copies have to be the same.
        let database = canonicalize(store.path())
            .await
            .map_err(|error| StoreError::failed(store.path(), error))?;
        let folder = database.with_file_name("attachments");
        // Only this account may look at what people have sent.
        let mut private = DirBuilder::new();
        let created = private.recursive(true).mode(0o700).create(&folder).await;
        created.map_err(|error| StoreError::failed(&folder, error))?;
        Ok(Self {
            store: store.clone(),
            leftovers: Arc::new(Leftovers::find(store, &folder).await?),
            folder: folder.into(),
            readers: Arc::new(Semaphore::new(READERS)),
            converters: Arc::new(Semaphore::new(CONVERTERS)),
        })
    }

    /// Keeps something for a message that is not sent yet.
    pub async fn add(&self, source: Source) -> Result<Attachment, AttachError> {
        let attachments = self.clone();
        // On a task of its own, so that a caller that stops waiting leaves nothing half done.
        let work = async move { attachments.add_now(source).await };
        self.store
            .on_own_task(work)
            .await
            .map_err(AttachError::Store)?
    }

    async fn add_now(&self, source: Source) -> Result<Attachment, AttachError> {
        let folder = self.folder.clone();
        let taken = self.read(move || take(source, &folder)).await?;
        if let Err(error) = self.keep(&taken).await {
            // Dropping it removes the copy, and a disk can be slow.
            let _ = spawn_blocking(move || drop(taken)).await;
            return Err(error);
        }
        if let Some(folder) = taken.folder {
            let _path = folder.keep();
        }
        Ok(taken.attachment)
    }

    /// Converts the copy if no agent takes it, and stores the record.
    async fn keep(&self, taken: &Taken) -> Result<(), AttachError> {
        if let Some(foreign) = &taken.foreign {
            let _place = self.converters.acquire().await;
            convert(Command::new(SIPS), foreign).await?;
        }
        let stored = self.store.add_attachment(&taken.attachment).await;
        stored.map_err(AttachError::Store)
    }

    /// Does work that reads files. If a disk does not answer, the work keeps its thread, but not the
    /// place of the next one.
    async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, AttachError> + Send + 'static,
    ) -> Result<T, AttachError> {
        let _place = self.readers.acquire().await;
        match timeout(PATIENCE, spawn_blocking(work)).await {
            Ok(finished) => self.store.joined(finished).map_err(AttachError::Store)?,
            Err(_) => Err(AttachError::Slow),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;

    use evomix_protocol::AttachmentKind;
    use tokio::task::yield_now;
    use tokio::time::{advance, pause, sleep};

    use super::convert::Foreign;
    use super::*;

    #[tokio::test]
    async fn a_disk_that_does_not_answer_holds_nobody_up() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        let attachments = Attachments::open(&store).await?;
        // From here on, only the test moves the clock.
        pause();
        let mut disks = Vec::new();
        let mut waiting = Vec::new();
        for _ in 0..READERS {
            let (disk, answer) = mpsc::channel::<()>();
            disks.push(disk);
            let attachments = attachments.clone();
            waiting.push(tokio::spawn(async move {
                let copies = attachments.folder.clone();
                let work = move || {
                    let copy = tempfile::tempdir_in(copies).map_err(AttachError::Copy)?;
                    let _ = answer.recv();
                    Ok(copy)
                };
                attachments.read(work).await
            }));
        }
        let next = {
            let attachments = attachments.clone();
            tokio::spawn(async move { attachments.read(|| Ok("its content")).await })
        };
        while fs::read_dir(&attachments.folder)?.count() < READERS {
            yield_now().await;
        }

        advance(Duration::from_secs(29)).await;
        // Whatever can go on does so in this time, which is not that of the clock.
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(1));
            yield_now().await;
        }
        assert!(!next.is_finished(), "all places are taken");
        advance(Duration::from_secs(2)).await;

        assert_eq!(next.await??, "its content");
        for result in waiting {
            assert!(matches!(result.await?, Err(AttachError::Slow)));
        }
        // The disks answer after all, and nobody waits for the copies any more.
        drop(disks);
        while fs::read_dir(&attachments.folder)?.count() > 0 {
            yield_now().await;
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_picture_waits_for_the_two_before_it() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let store = Store::open(&folder.path().join("sessions.db")).await?;
        let attachments = Attachments::open(&store).await?;
        let two = attachments.converters.clone().acquire_many_owned(2).await?;
        let taken = Taken {
            attachment: Attachment {
                id: "a".to_owned(),
                kind: AttachmentKind::Picture,
                name: "photo.heic".to_owned(),
                path: None,
                size: None,
                modified: None,
                copy: None,
            },
            folder: None,
            foreign: Some(Foreign {
                original: folder.path().join("nothing"),
                made: folder.path().join("photo.jpg"),
                format: "jpeg",
                shrinks: false,
            }),
        };

        let keeping = tokio::spawn(async move { attachments.keep(&taken).await });

        sleep(Duration::from_millis(100)).await;
        assert!(!keeping.is_finished());
        drop(two);
        assert!(keeping.await?.is_err(), "there is nothing to convert");
        Ok(())
    }
}
