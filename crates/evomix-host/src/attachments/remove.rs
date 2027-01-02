use std::collections::HashMap;
use std::fmt::Display;
use std::fs;
use std::future::Future;
use std::io::{self, ErrorKind};
use std::panic::resume_unwind;
use std::path::Path;
use std::pin::Pin;

use tokio::time::{Instant, timeout_at};

use super::disks::{Disks, LATE};
use super::{Attachments, name};
use crate::{Store, StoreError};

/// The folder of the copies is a link, and what a link points to is not ours to look at.
const LINKED: &str = "the folder of the copies is a symbolic link";

const NOT_AN_IDENTIFIER: &str = "a name that is no identifier was given";

/// What a sweep does for one attachment, as a future that can run on a task of its own.
type Removal = Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send>>;

/// Something that is still there although nobody needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uncleaned {
    /// The copy that could not be removed. None if EvoMix could not look for copies, or not empty the
    /// log of the database, which still has what was deleted.
    pub attachment: Option<String>,
    /// Why it could not be removed.
    pub reason: StoreError,
}

/// What earlier hosts have left.
pub(super) struct Leftovers {
    /// What was not sent.
    unsent: Vec<String>,
    /// Copies without a record. A host was stopped while it made or removed them.
    copies: Result<Vec<String>, StoreError>,
}

impl Leftovers {
    /// Reads what was there when EvoMix opened. The records have to answer by the deadline, or EvoMix does
    /// not open. Copies that do not answer in time are remembered, as a folder that cannot be read is.
    pub async fn find(
        store: &Store,
        folder: &Path,
        disks: &Disks,
        deadline: Instant,
    ) -> Result<Self, StoreError> {
        let records = match timeout_at(deadline, store.attachments()).await {
            Ok(records) => records?,
            Err(_) => return Err(StoreError::failed(store.path(), LATE)),
        };
        let records: HashMap<_, _> = records.into_iter().collect();
        let path = folder.to_owned();
        let copies = match disks.ask(deadline, move || listing(&path)).await {
            Some(Ok(mut copies)) => {
                copies.retain(|id| !records.contains_key(id));
                Ok(copies)
            }
            // People can read and write messages without the copies, so this is no reason to stop.
            Some(Err(error)) => Err(leftovers(folder, error)),
            None => Err(leftovers(folder, LATE)),
        };
        let unsent = records.into_iter().filter(|(_, was_sent)| !was_sent);
        Ok(Self {
            unsent: unsent.map(|(id, _)| id).collect(),
            copies,
        })
    }
}

impl Attachments {
    /// Removes something that was never sent. Does nothing if it was.
    pub async fn remove(&self, id: &str) -> Result<(), StoreError> {
        let (attachments, id) = (self.clone(), id.to_owned());
        // On a task of its own, so that a caller that stops waiting leaves no copy without a record.
        let work = async move {
            let deadline = Instant::now() + attachments.patience;
            attachments.forget_unsent_copy(&id, deadline).await
        };
        self.store.on_own_task(work).await?
    }

    /// Of what was there when it opened, removes everything that was never sent, except these. Then
    /// does what clean does.
    pub async fn keep_only(&self, ids: &[String]) -> Vec<Uncleaned> {
        self.sweep(Some(ids)).await
    }

    /// Removes the copies of deleted sessions, and the copies without a record that were there when
    /// it opened. Returns what has failed.
    pub async fn clean(&self) -> Vec<Uncleaned> {
        self.sweep(None).await
    }

    /// Removes nothing if a name is no identifier, or if the copies or the records cannot be read. The
    /// removals run at the same time, and reading the records is part of the same limit.
    async fn sweep(&self, keep: Option<&[String]>) -> Vec<Uncleaned> {
        if keep.is_some_and(|ids| !ids.iter().all(|id| name::is_identifier(id))) {
            return vec![unlooked(leftovers(&self.folder, NOT_AN_IDENTIFIER))];
        }
        let copies = match &self.leftovers.copies {
            Ok(copies) => copies.clone(),
            Err(error) => return vec![unlooked(error.clone())],
        };
        let deadline = Instant::now() + self.patience;
        let abandoned = match timeout_at(deadline, self.store.abandoned_attachments()).await {
            Ok(Ok(abandoned)) => abandoned,
            Ok(Err(error)) => return vec![unlooked(StoreError::Leftovers(Box::new(error)))],
            Err(_) => return vec![unlooked(leftovers(self.store.path(), LATE))],
        };
        let mut removals = Vec::new();
        if let Some(ids) = keep {
            removals.extend(self.unsent_removals(ids, deadline));
        }
        removals.extend(copies.iter().map(|id| self.copy_removal(id, deadline)));
        removals.extend(
            abandoned
                .iter()
                .map(|id| self.abandoned_removal(id, deadline)),
        );
        settle(&self.folder, deadline, removals).await
    }

    /// Forgets what was never sent and is not kept, and removes its copy.
    fn unsent_removals(&self, keep: &[String], deadline: Instant) -> Vec<(String, Removal)> {
        let unsent = self.leftovers.unsent.iter().filter(|id| !keep.contains(id));
        unsent
            .map(|id| {
                let (attachments, owned) = (self.clone(), id.clone());
                let work = async move {
                    // It can have been in the draft of a deleted session.
                    attachments.store.mark().await?;
                    attachments.forget_unsent_copy(&owned, deadline).await
                };
                (id.clone(), boxed(work))
            })
            .collect()
    }

    fn copy_removal(&self, id: &str, deadline: Instant) -> (String, Removal) {
        let (attachments, owned) = (self.clone(), id.to_owned());
        let work = async move { attachments.delete_with(&owned, deadline, remove_copy).await };
        (id.to_owned(), boxed(work))
    }

    fn abandoned_removal(&self, id: &str, deadline: Instant) -> (String, Removal) {
        let (attachments, owned) = (self.clone(), id.to_owned());
        let work = async move {
            // The record goes last, so that the next try finds what is left.
            attachments
                .delete_with(&owned, deadline, remove_copy)
                .await?;
            attachments.store.mark().await?;
            attachments.store.forget_abandoned(&owned).await
        };
        (id.to_owned(), boxed(work))
    }

    /// Forgets the record of something that was never sent, and then removes its copy. The record goes
    /// first, so the attachment is out of the message even if its copy stays.
    async fn forget_unsent_copy(&self, id: &str, deadline: Instant) -> Result<(), StoreError> {
        let forgotten = timeout_at(deadline, self.store.forget_unsent(id))
            .await
            .unwrap_or_else(|_| Err(removal(&self.folder.join(id), LATE)))?;
        match forgotten {
            Some(true) => self.delete_with(id, deadline, remove_copy).await,
            Some(false) | None => Ok(()),
        }
    }

    /// Removes the copy of one attachment if its disk answers before the deadline, and a removal that
    /// has begun goes on but counts as failed.
    pub(super) async fn delete_with<W>(
        &self,
        id: &str,
        deadline: Instant,
        work: W,
    ) -> Result<(), StoreError>
    where
        W: FnOnce(&Path, &str) -> Result<(), StoreError> + Send + 'static,
    {
        let copy = self.folder.join(id);
        if !name::is_identifier(id) {
            return Err(removal(&copy, NOT_AN_IDENTIFIER));
        }
        let (folder, id) = (self.folder.clone(), id.to_owned());
        let asked = self.disks.ask(deadline, move || {
            // A disk that answers too late must not start the removal.
            if Instant::now() < deadline {
                work(&folder, &id)
            } else {
                Err(removal(
                    &folder.join(&id),
                    "the removal did not begin in time",
                ))
            }
        });
        asked
            .await
            .unwrap_or_else(|| Err(removal(&copy, "the disk did not answer in time")))
    }
}

/// Starts the removals at the same time, each on a task of its own, and waits for each one until the
/// deadline. One that has not ended by then is reported: one that has begun goes on, and one that has
/// not begun does not begin.
async fn settle(
    folder: &Path,
    deadline: Instant,
    removals: Vec<(String, Removal)>,
) -> Vec<Uncleaned> {
    let started: Vec<_> = removals
        .into_iter()
        .map(|(id, work)| (id, tokio::spawn(work)))
        .collect();
    let mut uncleaned = Vec::new();
    for (id, task) in started {
        match timeout_at(deadline, task).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(reason))) => uncleaned.push(named(&id, reason)),
            Ok(Err(failed)) => match failed.try_into_panic() {
                Ok(panic) => resume_unwind(panic),
                Err(_) => uncleaned.push(named(
                    &id,
                    removal(&folder.join(&id), "the removal stopped"),
                )),
            },
            Err(_) => uncleaned.push(named(
                &id,
                removal(&folder.join(&id), "it did not end in time"),
            )),
        }
    }
    uncleaned
}

fn boxed(work: impl Future<Output = Result<(), StoreError>> + Send + 'static) -> Removal {
    Box::pin(work)
}

/// Removes the folder of a copy on the disk. A copy that is not there is removed already.
fn remove_copy(folder: &Path, id: &str) -> Result<(), StoreError> {
    let copy = folder.join(id);
    match fs::symlink_metadata(folder) {
        // Without a folder there is no copy.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(removal(&copy, error)),
        // Whatever a link points to is not ours to remove.
        Ok(about) if about.is_symlink() => return Err(removal(&copy, LINKED)),
        Ok(_) => {}
    }
    match fs::remove_dir_all(&copy) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(removal(&copy, error)),
        _ => Ok(()),
    }
}

/// The identifiers of all copies. Whatever else is in the folder is not from EvoMix. It reads the disk,
/// so it is called on a thread that waits for the disks.
fn listing(folder: &Path) -> io::Result<Vec<String>> {
    let mut copies = Vec::new();
    match fs::symlink_metadata(folder) {
        // The first copy creates it.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(copies),
        Err(error) => return Err(error),
        Ok(about) if about.is_symlink() => return Err(io::Error::other(LINKED)),
        Ok(_) => {}
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if let Ok(id) = entry.file_name().into_string()
            && name::is_identifier(&id)
            && entry.file_type()?.is_dir()
        {
            copies.push(id);
        }
    }
    Ok(copies)
}

fn leftovers(folder: &Path, reason: impl Display) -> StoreError {
    StoreError::Leftovers(Box::new(StoreError::failed(folder, reason)))
}

/// Something that could not be looked for, so no identifier names it.
fn unlooked(reason: StoreError) -> Uncleaned {
    Uncleaned {
        attachment: None,
        reason,
    }
}

fn named(id: &str, reason: StoreError) -> Uncleaned {
    Uncleaned {
        attachment: Some(id.to_owned()),
        reason,
    }
}

fn removal(path: &Path, reason: impl Display) -> StoreError {
    StoreError::Removal {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests;
