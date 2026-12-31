use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::path::Path;

use tokio::fs::{read_dir, remove_dir_all};

use super::{Attachments, name};
use crate::{Store, StoreError};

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
        let mut copies = copies(folder).await;
        if let Ok(copies) = &mut copies {
            copies.retain(|id| !records.contains_key(id));
        }
        let unsent = records.into_iter().filter(|(_, was_sent)| !was_sent);
        Ok(Self {
            unsent: unsent.map(|(id, _)| id).collect(),
            // People can read and write messages without the copies, so this is no reason to stop.
            copies: copies.map_err(|error| StoreError::failed(folder, error)),
        })
    }
}

impl Attachments {
    /// Removes something that was never sent. Does nothing if it was.
    pub async fn remove(&self, id: &str) -> Result<(), StoreError> {
        let (attachments, id) = (self.clone(), id.to_owned());
        // On a task of its own, so that a caller that stops waiting leaves no copy without a record.
        let work = async move {
            if attachments.store.forget_unsent(&id).await? {
                attachments.delete(&id).await?;
            }
            Ok(())
        };
        self.store.on_own_task(work).await?
    }

    /// Of what was there when it opened, removes what nobody needs any more: what was never sent,
    /// except these, copies without a record, and what belongs to deleted sessions.
    pub async fn keep_only(&self, ids: &[String]) -> Result<(), StoreError> {
        // One that cannot be removed does not hold up the others.
        let mut result = Ok(());
        for id in &self.leftovers.unsent {
            if !ids.contains(id) {
                result = result.and(self.remove(id).await);
            }
        }
        match &self.leftovers.copies {
            Ok(copies) => {
                for id in copies {
                    result = result.and(self.delete(id).await);
                }
            }
            Err(error) => result = result.and(Err(error.clone())),
        }
        result.and(self.clean().await)
    }

    /// Removes what belongs to deleted sessions.
    pub async fn clean(&self) -> Result<(), StoreError> {
        let mut result = Ok(());
        for id in self.store.abandoned_attachments().await? {
            // The record goes last, so that the next try finds what is left.
            let removed = match self.delete(&id).await {
                Ok(()) => self.store.forget_abandoned(&id).await,
                failed => failed,
            };
            result = result.and(removed);
        }
        result
    }

    /// Removes the folder of a copy, if there is one.
    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        let folder = self.folder.join(id);
        match remove_dir_all(&folder).await {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(StoreError::failed(&folder, error))
            }
            _ => Ok(()),
        }
    }
}

/// The identifiers of all copies. Whatever else is in the folder is not from EvoMix.
async fn copies(folder: &Path) -> io::Result<Vec<String>> {
    let mut copies = Vec::new();
    let mut entries = match read_dir(folder).await {
        // The first copy creates it.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(copies),
        entries => entries?,
    };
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
