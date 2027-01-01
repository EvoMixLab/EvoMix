//! What an agent has changed in a folder. The host takes a snapshot of the folder before and after the
//! agent works, with the person's own `git`, but without anything that a repository sets up.

use std::ffi::OsStr;
use std::fmt;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

mod git;
mod roots;
mod settings;
mod snapshot;

pub use git::{Git, GitError};
pub use roots::{Around, GitFolder, Root, repository_in, root_around};
pub use settings::Settings;
pub use snapshot::{FolderStore, Snapshot, SnapshotGap};

/// The name that Git gives to a content or a tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectId(String);

impl ObjectId {
    /// SHA-1 or SHA-256, in small letters as Git prints it.
    pub fn parse(text: &str) -> Option<Self> {
        let is_digit = |letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f');
        let fits = matches!(text.len(), 40 | 64) && text.bytes().all(is_digit);
        fits.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A file as a tree has it: Git's mode, and the name of the content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub mode: u32,
    pub object: ObjectId,
}

/// The path of a file as seen from the root. Bytes, because it does not have to be UTF-8. It never leads
/// out of the root, and never into a `.git`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoPath(Vec<u8>);

impl RepoPath {
    pub fn new(path: impl Into<Vec<u8>>) -> Option<Self> {
        let path = path.into();
        Self::fits(&path).then_some(Self(path))
    }

    fn fits(path: &[u8]) -> bool {
        let fits = |part: &[u8]| {
            !matches!(part, b"" | b"." | b"..") && !part.eq_ignore_ascii_case(b".git")
        };
        !path.contains(&0) && path.split(|byte| *byte == b'/').all(fits)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn as_path(&self) -> &Path {
        Path::new(OsStr::from_bytes(&self.0))
    }
}

impl fmt::Display for RepoPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&shown(&self.0))
    }
}

/// Bytes that are not UTF-8 stand as `\xE9`.
fn shown(name: &[u8]) -> String {
    let mut text = String::new();
    for chunk in name.utf8_chunks() {
        text.push_str(chunk.valid());
        for byte in chunk.invalid() {
            text.push_str(&format!("\\x{byte:02X}"));
        }
    }
    text
}
