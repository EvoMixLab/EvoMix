use std::mem::take;
use std::sync::Arc;

use super::index::{Index, list, name_in};
use super::look::look_again;
use super::objects::{MANY, Objects};
use super::records::Records;
use super::update::{Changes, lost};
use crate::changes::git::{failed, run};
use crate::changes::{GitError, ObjectId, RepoPath};
use crate::output::Ended;

/// With `--remove`, Git would take out a file that is away only for a moment, and say nothing.
const TAKE_IN: [&str; 4] = ["--add", "--replace", "-z", "--stdin"];

impl Index {
    /// Takes in all files that have changed. Git stops at one that has gone since the host has looked at it. Only
    /// the last try goes on with the others then.
    pub async fn apply(&mut self, changes: &mut Changes, is_last: bool) -> Result<(), GitError> {
        loop {
            let paths = take(&mut changes.changed);
            let error = match self.take(&paths).await {
                Ok(refused) => {
                    changes.closed.extend(refused);
                    return Ok(());
                }
                Err(error) if is_last => error,
                Err(error) => return Err(error),
            };
            let (tried, gone) = (paths.len(), changes.gone.len());
            let looked = self.look(paths, look_again).await?;
            changes.closed.extend(lost(&looked));
            for (path, seen) in looked {
                changes.add(path, seen);
            }
            if changes.changed.len() == tried {
                return Err(error);
            }
            let refused = self.remove(&changes.gone[gone..]).await?;
            changes.closed.extend(refused);
        }
    }

    /// Takes files out. Returns the names that Git refuses.
    pub async fn remove(&mut self, gone: &[RepoPath]) -> Result<Vec<Vec<u8>>, GitError> {
        let mut records = Records::new(self.settings.sha256);
        for path in gone {
            records.remove(path);
        }
        if records.is_empty() {
            return Ok(Vec::new());
        }
        self.tree = None;
        let arguments = ["-z", "--index-info"];
        let ended = self.ask("update-index", &arguments, records.text).await?;
        let refused = refused(&ended);
        let is_taken_out = |path: &&RepoPath| !refused.iter().any(|name| name == path.as_bytes());
        for path in gone.iter().filter(is_taken_out) {
            if !self.added.remove(path) {
                Arc::make_mut(&mut self.gone).insert(path.clone());
            }
        }
        Ok(refused)
    }

    /// Takes in files with their contents. Returns the names that Git refuses, such as `.Git`.
    async fn take(&mut self, paths: &[RepoPath]) -> Result<Vec<Vec<u8>>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        if paths.len() >= MANY && self.objects.git.stores_many_at_once() {
            self.store_at_once(paths).await?;
        }
        self.tree = None;
        let ended = self.store("update-index", &TAKE_IN, list(paths)).await?;
        Ok(refused(&ended))
    }

    /// Stores files as they are on the disk, in one pack. Git would write a file for each one whose line ends it
    /// could have to change, and that takes ten times as long. After this, it finds all others in the store.
    async fn store_at_once(&self, paths: &[RepoPath]) -> Result<(), GitError> {
        let Objects { git, place } = &self.objects;
        // The attributes of the store itself turn off every conversion.
        let mut command = git.command(place, Some(&self.root.folder));
        command.env("GIT_INDEX_FILE", self.place.join("as-they-are"));
        self.objects.hide_repositories(&mut command);
        self.objects.store_safely(&mut command);
        command.args(["-c", "core.bigFileThreshold=1", "update-index"]);
        command.arg("--remove").args(TAKE_IN);
        run("update-index", command, list(paths)).await?;
        Ok(())
    }

    /// Names everything that is in the index.
    pub async fn write_tree(&mut self) -> Result<ObjectId, GitError> {
        if let Some(tree) = &self.tree {
            return Ok(tree.clone());
        }
        let mut arguments = vec!["--missing-ok"];
        if !self.has_folders {
            if let Some(commit) = &self.commit {
                self.objects.keep_folders(commit).await?;
            }
            // Git 2.50 to 2.54 take the names of folders from the index, also if the store does not have them.
            arguments.push("--ignore-cache-tree");
        }
        let written = self.store("write-tree", &arguments, Vec::new());
        let tree = name_in(&written.await?)
            .ok_or_else(|| failed("write-tree", "it printed no name".to_owned()))?;
        self.has_folders = true;
        self.tree = Some(tree.clone());
        Ok(tree)
    }
}

fn refused(ended: &Ended) -> Vec<Vec<u8>> {
    let lines = ended.errors.split(|byte| *byte == b'\n');
    let refused = lines.filter_map(|line| line.strip_prefix(b"Ignoring path "));
    refused.map(<[u8]>::to_vec).collect()
}
