use std::collections::BTreeSet;
use std::fs::{File, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::disk::{is_missing, named, on_disk, remove_if_there};
use super::index::{Index, Stamp, set_back};
use super::look::there_again;
use super::objects::Objects;
use super::stores::{add_contents, lay_out};
use crate::changes::git::{ended, failed};
use crate::changes::roots::open;
use crate::changes::{Git, GitError, GitFolder, ObjectId, Root, Settings};

/// In bytes. The index of a million files has about a tenth of it. A file without an end would fill the disk.
const LARGEST: u64 = 1 << 30;

impl Index {
    /// Begins with a copy of the repository's index, so that Git does not read again what it knows.
    pub async fn copy(objects: &Objects, root: Root, settings: Settings) -> Result<Self, GitError> {
        let commit = last_commit(&objects.git, &root).await?;
        let (store, own, sha256) = (objects.place.clone(), root.git.clone(), settings.sha256);
        let head = commit.clone();
        let (place, copied) = on_disk(&objects.place, move || {
            begin(&store, own.as_ref(), sha256, head.as_ref())
        })
        .await?;
        Ok(Self {
            root,
            objects: objects.clone(),
            settings,
            place,
            commit,
            has_folders: false,
            copied,
            added: BTreeSet::new(),
            gone: Arc::default(),
            tree: None,
        })
    }

    pub async fn copy_again(&mut self) -> Result<(), GitError> {
        *self = Self::copy(&self.objects, self.root.clone(), self.settings.clone()).await?;
        Ok(())
    }

    /// Whether this index can stay, or has to be copied again. Also brings its rules up to date.
    pub async fn is_current(&self, root: &Root) -> Result<bool, GitError> {
        if root.git != self.root.git {
            return Ok(false);
        }
        let Some(git) = root.git.clone() else {
            return Ok(true);
        };
        let (copied, place) = (self.copied.clone(), self.place.clone());
        let (folder, gone) = (root.folder.clone(), Arc::clone(&self.gone));
        on_disk(&self.place, move || {
            copy_rules(&git, &place)?;
            let is_same = Stamp::of(&git.own.join("index"))? == copied;
            Ok(is_same && there_again(&folder, &*gone).is_empty())
        })
        .await
    }
}

pub(super) async fn last_commit(git: &Git, root: &Root) -> Result<Option<ObjectId>, GitError> {
    if root.git.is_none() {
        return Ok(None);
    }
    let mut command = git.reading(root);
    command.args(["rev-parse", "--verify", "--quiet", "HEAD"]);
    let ended = ended("rev-parse", command, Vec::new()).await?;
    let name = String::from_utf8_lossy(&ended.output);
    match ObjectId::parse(name.trim_end()) {
        Some(commit) if ended.status.success() => Ok(Some(commit)),
        _ if ended.status.code() == Some(1) && ended.errors.is_empty() => Ok(None),
        _ => Err(failed("rev-parse", ended.last_errors())),
    }
}

/// Makes the folder that Git takes for the repository, with a copy of its index if there is one.
fn begin(
    store: &Path,
    git: Option<&GitFolder>,
    sha256: bool,
    commit: Option<&ObjectId>,
) -> io::Result<(PathBuf, Option<Stamp>)> {
    let place = tempfile::Builder::new()
        .prefix("")
        .tempdir_in(store.join("roots"))?
        .keep();
    lay_out(&place, sha256, commit)?;
    let Some(git) = git else {
        return Ok((place, None));
    };
    add_contents(store, &git.common.join("objects"))?;
    copy_rules(git, &place)?;
    let index = git.own.join("index");
    let stamp = copy_index(&index, &place.join("index")).map_err(|error| named(&index, error))?;
    Ok((place, stamp))
}

fn copy_index(index: &Path, to: &Path) -> io::Result<Option<Stamp>> {
    let Some((mut file, about)) = open_if_there(index)? else {
        return Ok(None);
    };
    if !about.is_file() {
        return Err(io::Error::other(format!("{} is no file", index.display())));
    }
    let mut copy = File::create(to)?;
    io::copy(&mut file, &mut copy)?;
    set_back(&copy, about.modified()?)?;
    Ok(Some(Stamp::from(&about)))
}

/// Copies the rules that only count in this repository.
fn copy_rules(git: &GitFolder, place: &Path) -> io::Result<()> {
    for (from, name) in [
        (&git.common, "info/exclude"),
        (&git.common, "info/attributes"),
        (&git.own, "info/sparse-checkout"),
    ] {
        let (rules, copy) = (from.join(name), place.join(name));
        match open_if_there(&rules).map_err(|error| named(&rules, error))? {
            Some((mut file, about)) if about.is_file() => {
                io::copy(&mut file, &mut File::create(copy)?)?;
            }
            _ => remove_if_there(&copy)?,
        }
    }
    Ok(())
}

fn open_if_there(path: &Path) -> io::Result<Option<(File, Metadata)>> {
    let file = match open(path) {
        Err(error) if is_missing(&error) => return Ok(None),
        file => file?,
    };
    let about = file.metadata()?;
    if about.len() > LARGEST {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(Some((file, about)))
}
