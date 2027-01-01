use super::FolderStore;
use super::disk::{self, on_disk};
use super::index::Index;
use crate::changes::{Entry, GitError};

impl FolderStore {
    /// What a snapshot has of a file.
    pub async fn content(&self, entry: &Entry) -> Result<Vec<u8>, GitError> {
        let arguments = ["blob", entry.object.as_str()];
        let printed = self.objects.ask("cat-file", &arguments, Vec::new());
        Ok(printed.await?.output)
    }

    /// Deletes the folders of all other indexes, also those that an earlier start has left.
    pub(super) async fn keep_only(&self, index: Option<&Index>) -> Result<(), GitError> {
        let used = index.map(|index| index.place.clone());
        let roots = self.objects.place.join("roots");
        on_disk(&roots.clone(), move || {
            disk::keep_only(&roots, used.as_ref())
        })
        .await
    }
}
