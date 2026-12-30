use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use tokio::fs;

use super::{Host, NotTrusted, TrustError};
use crate::StoreError;

impl Host {
    /// Keeps the yes of a person to this folder, for every agent. Folders inside it need one of their
    /// own.
    pub async fn trust(&self, folder: &Path) -> Result<(), TrustError> {
        let real = real_folder(folder)
            .await
            .map_err(|reason| TrustError::Folder {
                path: folder.to_owned(),
                reason,
            })?;
        self.store.trust(&real).await.map_err(TrustError::Store)
    }

    /// What to ask before an agent may start in this folder, if anything.
    pub(super) async fn question(&self, real: &Path) -> Result<Option<NotTrusted>, StoreError> {
        if self.store.is_trusted(real).await? {
            return Ok(None);
        }
        let repository = repository_root(real).await;
        Ok(Some(NotTrusted {
            folder: real.to_owned(),
            repository: repository.filter(|root| root != real),
        }))
    }
}

/// The path of a folder that can be opened, without symbolic links.
pub(super) async fn real_folder(folder: &Path) -> io::Result<PathBuf> {
    let real = fs::canonicalize(folder).await?;
    drop(fs::read_dir(&real).await?);
    Ok(real)
}

/// The root of the Git repository around this folder, which can be the folder itself. For a folder in
/// a linked worktree it is the root of the main checkout.
pub(crate) async fn repository_root(folder: &Path) -> Option<PathBuf> {
    for root in folder.ancestors() {
        match fs::read_to_string(root.join(".git")).await {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            // A linked worktree and a submodule have a file there.
            Ok(link) => return Some(main_checkout(root, &link).await.unwrap_or(root.to_owned())),
            Err(_) => return Some(root.to_owned()),
        }
    }
    None
}

/// Where the repository of a linked worktree is. Returns nothing for a submodule, which has a
/// repository of its own, and if there is no main checkout.
async fn main_checkout(root: &Path, link: &str) -> Option<PathBuf> {
    let git = root.join(link.strip_prefix("gitdir:")?.trim());
    let common = fs::read_to_string(git.join("commondir")).await.ok()?;
    let common = fs::canonicalize(git.join(common.trim())).await.ok()?;
    let is_checkout = common.ends_with(".git");
    common
        .parent()
        .filter(|_| is_checkout)
        .map(ToOwned::to_owned)
}
