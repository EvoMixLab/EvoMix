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

    /// Deletes the folders of all other indexes, also those that an earlier start has left. If there is no
    /// index, the last snapshot can have failed while it stored something.
    pub(super) async fn keep_only(&self, index: Option<&Index>) -> Result<(), GitError> {
        let used = index.map(|index| index.place.clone());
        let [roots, taken, objects] =
            ["roots", "taken", "objects"].map(|name| self.objects.place.join(name));
        on_disk(&roots.clone(), move || {
            if used.is_none() {
                disk::remove_unfinished(&[taken, objects])?;
            }
            disk::keep_only(&roots, used.as_ref())
        })
        .await
    }
}
