use std::collections::BTreeSet;
use std::path::PathBuf;

use tokio::process::Command;

use crate::changes::git::run;
use crate::changes::{Git, GitError, ObjectId};
use crate::output::Ended;

/// From this many on, one pack is faster than a file for each content or folder.
pub(super) const MANY: usize = 100;

/// The contents that a store has, and those of the repositories, which it sees.
#[derive(Debug, Clone)]
pub(super) struct Objects {
    pub git: Git,
    /// The folder of the store.
    pub place: PathBuf,
}

impl Objects {
    /// Works on contents alone, without the files of a folder.
    pub fn command(&self) -> Command {
        self.git.command(&self.place, None)
    }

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

    /// For commands that store contents by their names. If Git found the same content in a repository, it
    /// would give that file a new time.
    pub fn hide_repositories(&self, command: &mut Command) {
        command.env("GIT_OBJECT_DIRECTORY", self.place.join("taken"));
    }

    /// For every command that stores something. Without the wait for the disk, a power cut could leave empty
    /// files. Git takes them for contents that it has, and never writes them again.
    pub fn store_safely(&self, command: &mut Command) {
        command.args(["-c", "core.compression=1"]);
        // Older ones wait for each content, which can take minutes.
        if self.git.stores_many_at_once() {
            command.args(["-c", "core.fsync=objects,pack-metadata"]);
            command.args(["-c", "core.fsyncMethod=batch"]);
        }
    }

    /// Copies the folders of this commit into the store. Git would store every folder that it does not see
    /// in a file of its own, which takes seconds in a large repository.
    pub async fn keep_folders(&self, commit: &ObjectId) -> Result<(), GitError> {
        let arguments = ["-r", "-d", "-z", commit.as_str()];
        let listed = self.ask("ls-tree", &arguments, Vec::new()).await?.output;
        let listed = String::from_utf8_lossy(&listed);
        // Submodules are `160000 commit`.
        let folders = listed.split('\0').filter_map(|line| {
            let folder = line.strip_prefix("040000 tree ")?;
            folder.split('\t').next()
        });
        let missing = self.missing(folders.collect()).await?;
        if missing.len() < MANY {
            return Ok(());
        }
        self.pack(&missing).await
    }

    /// Returns those that are not in the store itself.
    async fn missing(&self, names: BTreeSet<&str>) -> Result<Vec<String>, GitError> {
        if names.len() < MANY {
            return Ok(Vec::new());
        }
        let mut command = self.command();
        self.hide_repositories(&mut command);
        command.args(["cat-file", "--batch-check"]);
        let names: String = names.iter().map(|name| format!("{name}\n")).collect();
        let printed = run("cat-file", command, names.into_bytes()).await?.output;
        let printed = String::from_utf8_lossy(&printed);
        let missing = printed
            .lines()
            .filter_map(|line| line.strip_suffix(" missing"));
        Ok(missing.map(ToOwned::to_owned).collect())
    }

    async fn pack(&self, names: &[String]) -> Result<(), GitError> {
        let mut command = self.command();
        self.store_safely(&mut command);
        command.args(["pack-objects", "-q", "--window=0"]);
        command.arg(self.place.join("taken/pack/pack"));
        let names = names.join("\n") + "\n";
        run("pack-objects", command, names.into_bytes()).await?;
        Ok(())
    }
}
