use std::collections::BTreeSet;

use super::index::{Index, list, name_in};
use super::objects::MANY;
use super::records::Records;
use super::update::Changes;
use crate::changes::git::failed;
use crate::changes::{GitError, ObjectId, RepoPath};
use crate::output::Ended;

impl Index {
    /// Returns the names of everything that is closed.
    pub async fn apply(&mut self, changes: Changes) -> Result<BTreeSet<Vec<u8>>, GitError> {
        let mut closed = changes.closed;
        closed.extend(self.take(&changes.changed).await?);
        Ok(closed)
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
        Ok(refused(&ended))
    }

    /// Takes in files with their contents. Returns the names that Git refuses, such as `.Git`.
    async fn take(&mut self, paths: &[RepoPath]) -> Result<Vec<Vec<u8>>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let is_one_pack = paths.len() >= MANY && self.objects.git.stores_many_at_once();
        let options: &[&str] = if is_one_pack {
            &["core.bigFileThreshold=1"]
        } else {
            &[]
        };
        self.tree = None;
        let arguments = ["--add", "--remove", "--replace", "-z", "--stdin"];
        let input = list(paths);
        let ended = self
            .store("update-index", options, &arguments, input)
            .await?;
        Ok(refused(&ended))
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
        let written = self.store("write-tree", &[], &arguments, Vec::new());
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
