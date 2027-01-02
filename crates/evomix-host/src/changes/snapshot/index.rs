use std::collections::BTreeSet;
use std::fs::{File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::process::Command;

use super::disk::{is_missing, named};
use super::objects::Objects;
use crate::changes::git::run;
use crate::changes::{GitError, ObjectId, RepoPath, Root, Settings};
use crate::output::Ended;

/// An index that holds all files of one repository, or of a folder without one, as they are on the disk.
/// Only EvoMix uses it.
pub(super) struct Index {
    pub root: Root,
    pub objects: Objects,
    pub settings: Settings,
    /// The folder that Git takes for the repository.
    pub place: PathBuf,
    /// The last commit when this index began.
    pub commit: Option<ObjectId>,
    /// Whether the store has all folders that are in this index.
    pub has_folders: bool,
    /// The repository's index when this one began as its copy.
    pub copied: Option<Stamp>,
    /// Files that the repository's index does not have.
    pub added: BTreeSet<RepoPath>,
    /// Files that it has, and that have gone since. As new ones, Git could ignore them when they come back.
    pub gone: Arc<BTreeSet<RepoPath>>,
    /// Everything in it, unless something has changed since.
    pub tree: Option<ObjectId>,
}

impl Index {
    /// Runs a command that sees all contents, and stores none.
    pub async fn ask(
        &self,
        name: &'static str,
        arguments: &[&str],
        input: Vec<u8>,
    ) -> Result<Ended, GitError> {
        let mut command = self.command();
        command.arg(name).args(arguments);
        run(name, command, input).await
    }

    /// Runs a command that stores contents. It does not see those of the repositories.
    pub async fn store(
        &self,
        name: &'static str,
        arguments: &[&str],
        input: Vec<u8>,
    ) -> Result<Ended, GitError> {
        let mut command = self.command();
        self.objects.hide_repositories(&mut command);
        self.objects.store_safely(&mut command);
        command.arg(name).args(arguments);
        run(name, command, input).await
    }

    pub fn command(&self) -> Command {
        let Objects { git, place } = &self.objects;
        let mut command = git.command(&self.place, Some(&self.root.folder));
        command.env("GIT_OBJECT_DIRECTORY", place.join("objects"));
        self.settings.apply(&mut command);
        command
    }
}

/// What commands with `-z --stdin` read.
pub(super) fn list<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths {
        list.extend_from_slice(path.as_bytes());
        list.push(0);
    }
    list
}

/// The only name that a command has printed.
pub(super) fn name_in(printed: &Ended) -> Option<ObjectId> {
    ObjectId::parse(str::from_utf8(&printed.output).ok()?.trim_end())
}

/// Shows whether a file is still the same one, with the same content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stamp {
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    number: (u64, u64),
}

impl Stamp {
    pub fn of(path: &Path) -> io::Result<Option<Self>> {
        match path.metadata() {
            Ok(about) => Ok(Some(Self::from(&about))),
            Err(error) if is_missing(&error) => Ok(None),
            Err(error) => Err(named(path, error)),
        }
    }
}

impl From<&Metadata> for Stamp {
    fn from(about: &Metadata) -> Self {
        Self {
            size: about.len(),
            modified: (about.mtime(), about.mtime_nsec()),
            changed: (about.ctime(), about.ctime_nsec()),
            number: (about.dev(), about.ino()),
        }
    }
}

/// Git reads a file again if it is not older than the index, in whole seconds. So an index has to be older
/// than every change that Git could have missed while it was reading.
pub(super) fn set_back(index: &File, time: SystemTime) -> io::Result<()> {
    let earlier = time.checked_sub(Duration::from_secs(1)).unwrap_or(time);
    if index.metadata()?.modified()? > earlier {
        index.set_modified(earlier)?;
    }
    Ok(())
}
