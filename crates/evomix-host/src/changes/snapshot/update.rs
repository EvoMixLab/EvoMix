use std::collections::BTreeSet;
use std::fs::File;
use std::mem::take;
use std::path::Path;

use super::Work;
use super::disk::{is_missing, on_disk};
use super::index::{Index, set_back};
use super::look::{Seen, are_same, look, look_again};
use super::spelling::{Spelling, second_names};
use super::status::Found;
use crate::changes::git::run;
use crate::changes::settings::disk_ignores_capitals;
use crate::changes::{GitError, ObjectId, RepoPath};

/// How often files may come and go while Git reads them.
const TRIES: usize = 5;

/// What has to happen to the index.
#[derive(Default)]
pub(super) struct Changes {
    gone: Vec<RepoPath>,
    /// Files and links that Git has to read.
    pub changed: Vec<RepoPath>,
    /// Git shows more files when these changes are in the index, such as those in a folder that has taken the
    /// place of a file.
    shows_more: bool,
    /// What nobody can read.
    pub closed: BTreeSet<Vec<u8>>,
}

impl Changes {
    fn add(&mut self, path: RepoPath, seen: Seen) {
        match seen {
            Seen::Nothing => self.gone.push(path),
            Seen::Folder => {
                self.shows_more = true;
                self.gone.push(path);
            }
            Seen::Content => self.changed.push(path),
            Seen::Closed => drop(self.closed.insert(path.as_bytes().to_vec())),
        }
    }
}

impl Index {
    /// Brings it up to date with the files on the disk, and names all of them.
    pub async fn update(&mut self, work: &mut Work) -> Result<ObjectId, GitError> {
        let mut failures = 0;
        loop {
            match self.take_in(work).await {
                Ok(true) => break,
                Ok(false) => {}
                Err(error) => {
                    failures += 1;
                    if failures == TRIES {
                        return Err(error);
                    }
                }
            }
        }
        let tree = self.write_tree().await?;
        let (index, begun) = (self.place.join("index"), work.begun);
        on_disk(&self.place, move || match File::open(index) {
            // A folder without any file has none.
            Err(error) if is_missing(&error) => Ok(()),
            index => set_back(&index?, begun),
        })
        .await?;
        Ok(tree)
    }

    /// Returns whether that was all.
    async fn take_in(&mut self, work: &mut Work) -> Result<bool, GitError> {
        let found = self.status().await?;
        let mut changes = Changes {
            closed: found.closed,
            ..Changes::default()
        };
        let mut known = self.look(found.gone, look_again).await?;
        known.extend(self.look(found.changed, look).await?);
        for (path, seen) in known {
            changes.add(path, seen);
        }
        // First of all, because Git forgets the name of a folder with its last file, and because the attributes in
        // a deleted file count as long as it is in the index.
        let gone = take(&mut changes.gone);
        let refused = self.remove(&gone).await?;
        changes.shows_more |= refused.len() < gone.len() && self.hides_new_names().await?;
        changes.closed.extend(refused);
        let new = self.look(found.new, look).await?;
        for (path, seen) in self.as_git_writes_them(new).await? {
            changes.add(path, seen);
        }
        let is_all = !changes.shows_more;
        work.gaps.unreadable.extend(self.apply(changes).await?);
        work.gaps.repositories.extend(found.repositories);
        Ok(is_all)
    }

    async fn status(&self) -> Result<Found, GitError> {
        let mut command = self.command();
        // It may note in the index which files it has read again, because this index is our own.
        command.env("GIT_OPTIONAL_LOCKS", "1");
        command.args(["status", "--porcelain=v2", "-z", "--untracked-files=all"]);
        command.args(["--no-renames", "--ignore-submodules=all"]);
        Found::read(&run("status", command, Vec::new()).await?)
    }

    /// Whether Git takes a new name for a known one that has other capitals, although this disk tells them
    /// apart. Then somebody has copied the repository with its settings from another disk.
    async fn hides_new_names(&self) -> Result<bool, GitError> {
        if !self.settings.ignores_capitals() {
            return Ok(false);
        }
        let folder = self.root.folder.clone();
        on_disk(&self.root.folder, move || {
            Ok(!disk_ignores_capitals(&folder))
        })
        .await
    }

    /// Gives new files their names in the index. `git add` puts each of them into the folder that Git knows,
    /// whatever its name is on the disk. A second name for a known file is no new one.
    async fn as_git_writes_them(
        &self,
        new: Vec<(RepoPath, Seen)>,
    ) -> Result<Vec<(RepoPath, Seen)>, GitError> {
        if new.is_empty() {
            return Ok(new);
        }
        let known = self.ask("ls-files", &["-z"], Vec::new()).await?.output;
        let folder = self.root.folder.clone();
        let ignores_capitals = self.settings.ignores_capitals();
        on_disk(&self.root.folder, move || {
            let second = second_names(&folder, &known, &new);
            let spelling = ignores_capitals.then(|| Spelling::of(&known));
            let in_index = |path: &RepoPath| {
                let known = spelling.as_ref()?.known(path)?;
                // The setting can be wrong, for example after somebody has copied the repository.
                are_same(&folder, [&known, path]).then_some(known)
            };
            let new = new.into_iter().filter(|(path, _)| !second.contains(path));
            let written = new.map(|(path, seen)| (in_index(&path).unwrap_or(path), seen));
            Ok(written.collect())
        })
        .await
    }

    async fn look(
        &self,
        paths: BTreeSet<RepoPath>,
        look: fn(&Path, &RepoPath) -> Seen,
    ) -> Result<Vec<(RepoPath, Seen)>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let folder = self.root.folder.clone();
        on_disk(&self.root.folder, move || {
            let looked = paths.into_iter().map(|path| {
                let seen = look(&folder, &path);
                (path, seen)
            });
            Ok(looked.collect())
        })
        .await
    }
}
