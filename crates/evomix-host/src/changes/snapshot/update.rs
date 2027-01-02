use std::collections::BTreeSet;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use super::Work;
use super::disk::{is_missing, on_disk};
use super::index::{Index, set_back};
use super::look::{Seen, are_same, look, look_again, there_again};
use super::spelling::{Spelling, second_names};
use super::status::Found;
use crate::changes::git::run;
use crate::changes::settings::disk_ignores_capitals;
use crate::changes::{GitError, ObjectId, RepoPath};

/// What has to happen to the index.
#[derive(Default)]
pub(super) struct Changes {
    /// Where the host has found no file and no link.
    pub gone: Vec<RepoPath>,
    /// Files and links that Git has to read.
    pub changed: Vec<RepoPath>,
    /// Git shows more files when these changes are in the index, such as those in a folder that has taken the
    /// place of a file.
    shows_more: bool,
    /// What nobody can read, and what was there only for a moment.
    pub closed: BTreeSet<Vec<u8>>,
}

impl Changes {
    pub fn add(&mut self, path: RepoPath, seen: Seen) {
        match seen {
            Seen::Nothing | Seen::Other => self.gone.push(path),
            Seen::Folder => {
                self.shows_more = true;
                self.gone.push(path);
            }
            Seen::Content => self.changed.push(path),
            Seen::Closed => drop(self.closed.insert(path.as_bytes().to_vec())),
        }
    }
}

/// The names of what has gone since Git or the host has seen it. It can have another name now.
pub(super) fn lost(looked: &[(RepoPath, Seen)]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let gone = looked
        .iter()
        .filter(|(_, seen)| matches!(seen, Seen::Nothing));
    gone.map(|(path, _)| path.as_bytes().to_vec())
}

impl Index {
    /// Brings it up to date with the files on the disk, and names all of them.
    pub async fn update(&mut self, work: &mut Work) -> Result<ObjectId, GitError> {
        loop {
            work.tries += 1;
            match self.take_in(work).await {
                Ok(true) => break,
                Err(error) if work.is_last_try() => return Err(error),
                _ => {}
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

    /// Returns whether that was all. What it has missed is a gap if the host cannot begin again.
    async fn take_in(&mut self, work: &mut Work) -> Result<bool, GitError> {
        let mut found = self.status().await?;
        let changed = self.look(found.changed, look).await?;
        let new = self.look(found.new, look).await?;
        found.lost.extend(lost(&changed).chain(lost(&new)));
        if !found.lost.is_empty() && work.can_begin_again() {
            return Ok(false);
        }
        let mut changes = Changes {
            closed: &found.closed | &found.lost,
            ..Changes::default()
        };
        let gone = self.look(found.gone, look_again).await?;
        for (path, seen) in gone.into_iter().chain(changed) {
            changes.add(path, seen);
        }
        // First of all, because Git forgets the name of a folder with its last file, and because the attributes in
        // a deleted file count as long as it is in the index.
        let refused = self.remove(&changes.gone).await?;
        let has_removed = refused.len() < changes.gone.len();
        changes.shows_more = has_removed && (changes.shows_more || self.hides_new_names().await?);
        changes.closed.extend(refused);
        for (path, seen) in self.as_git_writes_them(new).await? {
            self.added.insert(path.clone());
            changes.add(path, seen);
        }
        self.apply(&mut changes, !work.can_begin_again()).await?;
        let back = self.back_again(changes.gone).await?;
        if !back.is_empty() && work.can_begin_again() {
            if back.iter().any(|path| self.gone.contains(path)) {
                // As a new file, Git could ignore it now, or give it another name.
                self.copy_again().await?;
            }
            return Ok(false);
        }
        let back = back.iter().map(|path| path.as_bytes().to_vec());
        work.gaps.unreadable.extend(changes.closed);
        work.gaps.unreadable.extend(back);
        work.gaps.repositories.extend(found.repositories);
        Ok(!changes.shows_more)
    }

    /// Which files are there again, of these and of all that Git knows. Others can delete a file and write it again,
    /// and then it was away only while somebody looked.
    async fn back_again(&self, gone: Vec<RepoPath>) -> Result<Vec<RepoPath>, GitError> {
        let (folder, known) = (self.root.folder.clone(), Arc::clone(&self.gone));
        on_disk(&self.root.folder, move || {
            let new = gone.iter().filter(|path| !known.contains(*path));
            Ok(there_again(&folder, known.iter().chain(new)))
        })
        .await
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

    pub async fn look(
        &self,
        paths: impl IntoIterator<Item = RepoPath>,
        look: fn(&Path, &RepoPath) -> Seen,
    ) -> Result<Vec<(RepoPath, Seen)>, GitError> {
        let paths: Vec<RepoPath> = paths.into_iter().collect();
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
