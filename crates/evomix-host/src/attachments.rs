//! What people add to messages. A picture, and whatever has no file of its own, is copied into a
//! folder next to the database.

mod convert;
pub(crate) mod disks;
mod error;
mod files;
mod format;
mod name;
mod path;
mod remove;
mod take;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use evomix_protocol::Attachment;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout_at};

use crate::{Store, StoreError};
use convert::{SIPS, convert};
use disks::{Disks, LATE};
pub use error::{AttachError, Unsendable};
pub(crate) use files::Files;
use remove::Leftovers;
pub use remove::Uncleaned;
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
    files: Files,
    leftovers: Arc<Leftovers>,
    disks: Disks,
    readers: Arc<Semaphore>,
    converters: Arc<Semaphore>,
    patience: Duration,
}

impl Attachments {
    /// Neither creates nor removes anything. What earlier hosts have left stays for now.
    pub async fn open(store: &Store) -> Result<Self, StoreError> {
        Self::open_with(store, PATIENCE).await
    }

    /// Like open, with this much time for reading and removing. Tests give less.
    async fn open_with(store: &Store, patience: Duration) -> Result<Self, StoreError> {
        // What opening reads shares one limit, so that opening takes at most that long.
        let deadline = Instant::now() + patience;
        let disks = Disks::new();
        // The database can be opened through a symbolic link, and the copies have to be the same.
        let path = store.path().to_owned();
        let database = match disks.ask(deadline, move || fs::canonicalize(path)).await {
            Some(database) => database.map_err(|error| StoreError::failed(store.path(), error))?,
            None => return Err(StoreError::failed(store.path(), LATE)),
        };
        let folder: Arc<Path> = database.with_file_name("attachments").into();
        let leftovers = Leftovers::find(store, &folder, &disks, deadline).await?;
        let files = Files::open(folder.clone(), disks.clone(), deadline).await?;
        Ok(Self {
            store: store.clone(),
            leftovers: Arc::new(leftovers),
            files,
            folder,
            disks,
            readers: Arc::new(Semaphore::new(READERS)),
            converters: Arc::new(Semaphore::new(CONVERTERS)),
            patience,
        })
    }

    pub fn files(&self) -> &Files {
        &self.files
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
            self.discard(taken).await;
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

    /// Removes the copy of something that is not kept, within the limit and the threads of the other work
    /// with disks. A copy that stays has no record, so the next sweep finds it.
    async fn discard(&self, taken: Taken) {
        let Some(folder) = taken.folder else { return };
        // Dropping the folder here would remove the copy outside the limit, so only its path goes on.
        let path = folder.keep();
        let deadline = Instant::now() + self.patience;
        let _ = self
            .disks
            .ask(deadline, move || fs::remove_dir_all(path))
            .await;
    }

    /// Does work that reads files. The thirty seconds start with the call, so they include the wait for a
    /// place. If a disk does not answer, the work keeps its thread, but not the place of the next one.
    async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, AttachError> + Send + 'static,
    ) -> Result<T, AttachError> {
        let deadline = Instant::now() + self.patience;
        let place = timeout_at(deadline, self.readers.acquire())
            .await
            .map_err(|_| AttachError::Slow)?;
        // Nothing closes the places, so a closed one is a bug, reported as a file that cannot be read.
        let _place = place.map_err(|error| AttachError::Access(io::Error::other(error)))?;
        let read = self.disks.ask(deadline, work).await;
        read.unwrap_or(Err(AttachError::Slow))
    }
}

#[cfg(test)]
mod tests;
