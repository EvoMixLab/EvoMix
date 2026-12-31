use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use rustix::fs::OFlags;
use tokio::fs;
use tokio::io::AsyncReadExt;

use super::{Host, NotTrusted, TrustError};
use crate::StoreError;

/// In bytes. The files in which Git names another folder hold only its path.
const LONGEST_LINK: u64 = 8 * 1024;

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
        match read_link(&root.join(".git")).await {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            // A linked worktree and a submodule have a file there.
            Ok(link) => return Some(main_checkout(root, &link).await.unwrap_or(root.to_owned())),
            Err(_) => return Some(root.to_owned()),
        }
    }
    None
}

/// Where the repository of a linked worktree is. Returns nothing for a submodule, which has a
/// repository of its own, and if there is no main checkout. A folder can claim to belong to any
/// repository, so that one needs an entry that is not for another folder. When somebody has moved the
/// worktree without telling Git, its entry leads to a place that is empty.
async fn main_checkout(root: &Path, link: &str) -> Option<PathBuf> {
    let entry = root.join(link.strip_prefix("gitdir:")?.trim());
    let entry = fs::canonicalize(entry).await.ok()?;
    let repository = linked(&entry, "commondir").await?;
    let owner = linked(&entry, "gitdir").await;
    let is_known = entry.parent()? == repository.join("worktrees")
        && owner.is_none_or(|owner| owner == root.join(".git"));
    let is_checkout = repository.ends_with(".git");
    let main = repository.parent()?;
    (is_known && is_checkout).then(|| main.to_owned())
}

/// The path that this file of a worktree's entry holds, without symbolic links.
async fn linked(entry: &Path, file: &str) -> Option<PathBuf> {
    let link = read_link(&entry.join(file)).await.ok()?;
    fs::canonicalize(entry.join(link.trim())).await.ok()
}

/// Nobody has said yes to the folder yet, so anything can be in the place of the file. Without the
/// flag, a named pipe would wait for somebody who writes into it.
async fn read_link(path: &Path) -> io::Result<String> {
    let mut options = fs::OpenOptions::new();
    let flags = OFlags::NONBLOCK.bits().cast_signed();
    let file = options.read(true).custom_flags(flags).open(path).await?;
    let mut link = String::new();
    file.take(LONGEST_LINK).read_to_string(&mut link).await?;
    Ok(link)
}
