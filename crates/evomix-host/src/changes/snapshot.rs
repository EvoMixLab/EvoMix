use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::sync::Mutex;
use tokio::time::timeout;

use super::git::failed;
use super::{GitError, ObjectId, RepoPath, Root, Settings, repository_in, shown};
use index::Index;
use objects::Objects;

mod apply;
mod copy;
mod disk;
mod index;
mod look;
mod objects;
mod records;
mod spelling;
mod status;
mod stores;
mod trees;
mod update;

/// How long a snapshot may take, together with waiting for the one before.
const LIMIT: Duration = Duration::from_secs(10);
/// How many times the host tries it, because files can come and go while Git reads them.
const TRIES: usize = 5;

/// The store and the index of one folder, which only EvoMix uses.
pub struct FolderStore {
    objects: Objects,
    folder: PathBuf,
    sha256: bool,
    known: Arc<Mutex<Option<Index>>>,
}

/// All files of a folder at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Everything that `git add -A` and a commit would hold.
    pub tree: ObjectId,
    /// What it does not know. A file that belongs here must never count as missing or as new.
    pub gaps: Vec<SnapshotGap>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotGap {
    /// These repositories are missing.
    Repositories { names: Vec<String>, reason: String },
    /// Files and folders that nobody can read, that Git never takes in, or that have gone or come back while the host
    /// was looking for the last time.
    Unreadable { names: Vec<String> },
}

impl FolderStore {
    /// Waits for its turn.
    pub async fn snapshot(&self) -> Result<Snapshot, GitError> {
        in_time(async {
            let mut slot = self.known.lock().await;
            self.take(&mut slot).await
        })
        .await
    }

    async fn take(&self, slot: &mut Option<Index>) -> Result<Snapshot, GitError> {
        // If anything fails or takes too long, nothing is left here, and the next one begins again.
        let known = slot.take();
        self.keep_only(known.as_ref()).await?;
        let mut work = Work::new();
        let (index, tree) = self.look_at(known, &mut work).await?;
        *slot = Some(index);
        Ok(Snapshot {
            tree,
            gaps: work.gaps.into_list(),
        })
    }

    /// Brings the index up to date, and names all files in it.
    async fn look_at(
        &self,
        index: Option<Index>,
        work: &mut Work,
    ) -> Result<(Index, ObjectId), GitError> {
        let folder = self.folder.clone();
        let git = repository_in(&folder).await;
        let git = git.map_err(|error| GitError::Disk(error.to_string()))?;
        let root = Root { folder, git };
        let mut settings = Settings::read(&self.objects.git, &root).await?;
        if settings.sha256 != self.sha256 {
            if root.git.is_some() {
                let [own, first] = [settings.sha256, self.sha256]
                    .map(|sha256| if sha256 { "SHA-256" } else { "SHA-1" });
                let reason =
                    format!("this repository uses {own}, but EvoMix began with {first} here");
                return Err(failed("status", reason));
            }
            settings.sha256 = self.sha256;
        }
        let mut index = match index {
            Some(index) if index.is_current(&root).await? => Index {
                // The last snapshot can have used a Git that has gone since.
                objects: self.objects.clone(),
                settings,
                ..index
            },
            _ => Index::copy(&self.objects, root, settings).await?,
        };
        let tree = index.update(work).await?;
        Ok((index, tree))
    }
}

async fn in_time<T>(work: impl Future<Output = Result<T, GitError>>) -> Result<T, GitError> {
    let ended = timeout(LIMIT, work).await;
    ended.unwrap_or(Err(GitError::TimedOut))
}

/// What comes together while a snapshot is made.
struct Work {
    begun: SystemTime,
    tries: usize,
    gaps: Gaps,
}

impl Work {
    fn new() -> Self {
        Self {
            begun: SystemTime::now(),
            tries: 0,
            gaps: Gaps::default(),
        }
    }

    fn is_last_try(&self) -> bool {
        self.tries >= TRIES
    }

    /// Whether to begin again because files have gone or come back meanwhile. In some folders they do that all the
    /// time, and a try can take long in a large one. So in the end, the host goes on without them.
    fn can_begin_again(&self) -> bool {
        let passed = self.begun.elapsed().unwrap_or(LIMIT);
        !self.is_last_try() && passed < LIMIT / 2
    }
}

#[derive(Default)]
struct Gaps {
    repositories: BTreeSet<RepoPath>,
    unreadable: BTreeSet<Vec<u8>>,
}

impl Gaps {
    fn into_list(self) -> Vec<SnapshotGap> {
        let mut gaps = Vec::new();
        if !self.repositories.is_empty() {
            let names = self.repositories.iter().map(RepoPath::to_string);
            gaps.push(SnapshotGap::Repositories {
                names: names.collect(),
                reason: "EvoMix does not look into them yet".to_owned(),
            });
        }
        if !self.unreadable.is_empty() {
            let names = self.unreadable.iter().map(|name| shown(name)).collect();
            gaps.push(SnapshotGap::Unreadable { names });
        }
        gaps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_snapshot_begins_again_only_while_there_is_time() {
        let mut work = Work::new();
        work.begun -= LIMIT * 2 / 5;
        assert!(work.can_begin_again());

        work.begun -= LIMIT / 10;
        assert!(!work.can_begin_again());

        work.begun = SystemTime::now();
        work.tries = TRIES;
        assert!(!work.can_begin_again());
    }
}
