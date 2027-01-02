use std::collections::BTreeSet;

use crate::changes::git::failed;
use crate::changes::{GitError, RepoPath};
use crate::output::Ended;

/// What `git status` has found.
#[derive(Debug, Default)]
pub(super) struct Found {
    /// Known files that differ from the index.
    pub changed: BTreeSet<RepoPath>,
    /// Known files that are not there any more. Something else can stand at their path, or lead on from it.
    pub gone: BTreeSet<RepoPath>,
    pub new: BTreeSet<RepoPath>,
    /// Folders with a repository of their own.
    pub repositories: BTreeSet<RepoPath>,
    /// The names of what Git could not read, and of what it never takes in.
    pub closed: BTreeSet<Vec<u8>>,
    /// The names of what Git has seen, and then it was not there any more.
    pub lost: BTreeSet<Vec<u8>>,
}

/// Also if something else has taken the place of a folder.
const HAS_GONE: [&[u8]; 2] = [b"No such file or directory", b"Not a directory"];

impl Found {
    /// Reads what `--porcelain=v2 -z --no-renames` prints.
    pub fn read(printed: &Ended) -> Result<Self, GitError> {
        let mut found = Self::default();
        for record in printed.output.split(|byte| *byte == 0) {
            let known = match record {
                [] => Some(()),
                // The second letter is about the file, and the first one about the last commit.
                [b'1', b' ', _, b'.', ..] => Some(()),
                [b'1', ..] => found.add_known(record, 5, 8),
                [b'u', ..] => found.add_known(record, 6, 10),
                [b'?', b' ', name @ ..] => found.add_new(name),
                _ => None,
            };
            if known.is_none() {
                let record = String::from_utf8_lossy(record);
                return Err(failed("status", format!("it printed {record:?}")));
            }
        }
        found.read_errors(&printed.errors);
        Ok(found)
    }

    /// The fields with these numbers are the mode of the file and its path, which can have spaces.
    fn add_known(&mut self, record: &[u8], mode: usize, path: usize) -> Option<()> {
        let fields: Vec<&[u8]> = record.splitn(path + 1, |byte| *byte == b' ').collect();
        let path = RepoPath::new(*fields.get(path)?)?;
        if *fields.get(mode)? == b"000000" {
            self.gone.insert(path);
        } else {
            self.changed.insert(path);
        }
        Some(())
    }

    fn add_new(&mut self, name: &[u8]) -> Option<()> {
        let folder = name.strip_suffix(b"/");
        match (RepoPath::new(folder.unwrap_or(name)), folder) {
            (Some(path), Some(_)) => self.repositories.insert(path),
            (Some(path), None) => self.new.insert(path),
            (None, _) => self.closed.insert(name.to_vec()),
        };
        Some(())
    }

    /// Takes the names from messages such as `warning: could not open directory 'name/': Permission denied`, or
    /// `name: Permission denied` for a file that Git knows. A name can also have a line break. In the place of other
    /// signs without a letter, Git prints a question mark.
    fn read_errors(&mut self, errors: &[u8]) {
        let speaks = [&b"warning: "[..], b"error: ", b"fatal: ", b"hint: "];
        let mut rest = errors;
        loop {
            let (text, behind, has_name) =
                match rest.strip_prefix(b"warning: could not open directory '") {
                    Some(text) => (text, &b"': "[..], true),
                    None => (
                        rest,
                        &b": "[..],
                        !speaks.iter().any(|start| rest.starts_with(start)),
                    ),
                };
            let is_behind = |signs: &[u8]| signs == behind;
            let Some(reason) = text.windows(behind.len()).position(is_behind) else {
                return;
            };
            let length = text[reason..].iter().position(|byte| *byte == b'\n');
            let end = length.map_or(text.len(), |length| reason + length);
            let name = text[..end].windows(behind.len()).rposition(is_behind);
            if has_name && let Some(name) = name {
                let has_gone = HAS_GONE.contains(&&text[name + behind.len()..end]);
                let names = if has_gone {
                    &mut self.lost
                } else {
                    &mut self.closed
                };
                names.insert(text[..name].to_vec());
            }
            rest = text.get(end + 1..).unwrap_or_default();
        }
    }
}
