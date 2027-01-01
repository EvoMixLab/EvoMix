use std::collections::HashMap;
use std::fmt::Display;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use tokio::fs::{read_dir, symlink_metadata};
use tokio::time::Instant;

use super::{Attachments, name};
use crate::{Store, StoreError};

/// The folder of the copies is a link, and what a link points to is not ours to look at.
const LINKED: &str = "the folder of the copies is a symbolic link";

const NOT_AN_IDENTIFIER: &str = "a name that is no identifier was given";

/// Something that is still there although nobody needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uncleaned {
    /// The copy that could not be removed. None if EvoMix could not look for copies.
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
    pub async fn find(store: &Store, folder: &Path) -> Result<Self, StoreError> {
        let records: HashMap<_, _> = store.attachments().await?.into_iter().collect();
        let copies = match copies(folder).await {
            Ok(mut copies) => {
                copies.retain(|id| !records.contains_key(id));
                Ok(copies)
            }
            // People can read and write messages without the copies, so this is no reason to stop.
            Err(error) => Err(leftovers(folder, error)),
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

    /// Removes nothing if a name is no identifier, or if the copies or the records cannot be read.
    async fn sweep(&self, keep: Option<&[String]>) -> Vec<Uncleaned> {
        if keep.is_some_and(|ids| !ids.iter().all(|id| name::is_identifier(id))) {
            return vec![unlooked(leftovers(&self.folder, NOT_AN_IDENTIFIER))];
        }
        let copies = match &self.leftovers.copies {
            Ok(copies) => copies.clone(),
            Err(error) => return vec![unlooked(error.clone())],
        };
        let abandoned = match self.store.abandoned_attachments().await {
            Ok(abandoned) => abandoned,
            Err(error) => return vec![unlooked(StoreError::Leftovers(Box::new(error)))],
        };
        let deadline = Instant::now() + self.patience;
        let mut uncleaned = Vec::new();
        if let Some(ids) = keep {
            uncleaned.extend(self.remove_unsent(ids, deadline).await);
        }
        uncleaned.extend(self.remove_copies(&copies, deadline).await);
        uncleaned.extend(self.remove_abandoned(&abandoned, deadline).await);
        uncleaned
    }

    /// Forgets what was never sent and is not kept, and removes its copy.
    async fn remove_unsent(&self, keep: &[String], deadline: Instant) -> Vec<Uncleaned> {
        let mut uncleaned = Vec::new();
        for id in &self.leftovers.unsent {
            if !keep.contains(id)
                && let Err(reason) = self.forget_unsent_copy(id, deadline).await
            {
                uncleaned.push(named(id, reason));
            }
        }
        uncleaned
    }

    /// Forgets the record of something that was never sent, and then removes its copy. The record goes
    /// first, so the attachment is out of the message even if its copy stays.
    async fn forget_unsent_copy(&self, id: &str, deadline: Instant) -> Result<(), StoreError> {
        match self.store.forget_unsent(id).await? {
            Some(true) => self.delete_with(id, deadline, remove_copy).await,
            Some(false) | None => Ok(()),
        }
    }

    async fn remove_copies(&self, copies: &[String], deadline: Instant) -> Vec<Uncleaned> {
        let mut uncleaned = Vec::new();
        for id in copies {
            if let Err(reason) = self.delete_with(id, deadline, remove_copy).await {
                uncleaned.push(named(id, reason));
            }
        }
        uncleaned
    }

    async fn remove_abandoned(&self, abandoned: &[String], deadline: Instant) -> Vec<Uncleaned> {
        let mut uncleaned = Vec::new();
        for id in abandoned {
            // The record goes last, so that the next try finds what is left.
            let removed = match self.delete_with(id, deadline, remove_copy).await {
                Ok(()) => self.store.forget_abandoned(id).await,
                failed => failed,
            };
            if let Err(reason) = removed {
                uncleaned.push(named(id, reason));
            }
        }
        uncleaned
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

/// The identifiers of all copies. Whatever else is in the folder is not from EvoMix.
async fn copies(folder: &Path) -> io::Result<Vec<String>> {
    let mut copies = Vec::new();
    match symlink_metadata(folder).await {
        // The first copy creates it.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(copies),
        Err(error) => return Err(error),
        Ok(about) if about.is_symlink() => return Err(io::Error::other(LINKED)),
        Ok(_) => {}
    }
    let mut entries = read_dir(folder).await?;
    while let Some(entry) = entries.next_entry().await? {
        if let Ok(name) = entry.file_name().into_string()
            && name::is_identifier(&name)
            && entry.file_type().await?.is_dir()
        {
            copies.push(name);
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
