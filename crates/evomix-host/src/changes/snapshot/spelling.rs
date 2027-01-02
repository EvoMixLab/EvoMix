use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::look::{Seen, is_beyond_a_link};
use crate::changes::RepoPath;

/// How Git writes the folders that it knows. On a disk that ignores capitals, a folder can have another name.
pub(super) struct Spelling(HashMap<Vec<u8>, Vec<u8>>);

impl Spelling {
    /// Takes what `ls-files -z` prints. Of several names for one folder, the first one counts for Git.
    pub fn of(files: &[u8]) -> Self {
        let (mut folders, mut last) = (HashMap::new(), &b""[..]);
        for file in files.split(|byte| *byte == 0) {
            let around = ends(file).last().map_or(&b""[..], |end| &file[..end]);
            if around != last {
                last = around;
                for end in ends(file) {
                    let folder = &file[..end];
                    let small = folder.to_ascii_lowercase();
                    folders.entry(small).or_insert_with(|| folder.to_vec());
                }
            }
        }
        Self(folders)
    }

    /// The name that `git add` would give to a new file, if it is another one.
    pub fn known(&self, path: &RepoPath) -> Option<RepoPath> {
        let small = path.as_bytes().to_ascii_lowercase();
        let (mut name, mut begin) = (path.as_bytes().to_vec(), 0);
        for end in ends(&small) {
            if let Some(folder) = self.0.get(&small[..end]) {
                name[begin..end].copy_from_slice(&folder[begin..end]);
                begin = end + 1;
            }
        }
        RepoPath::new(name).filter(|name| name != path)
    }
}

/// Finds new names that lead to a file which Git knows under another one. Many disks ignore capitals, how an accent
/// is written, and whether there is an `ß` or an `ss`. Git notices this only for letters without accents, and only if
/// its settings say so.
pub(super) fn second_names(
    folder: &Path,
    files: &[u8],
    new: &[(RepoPath, Seen)],
) -> HashSet<RepoPath> {
    let new = new.iter().map(|(path, _)| path);
    let names = new.clone().map(|path| in_capitals(path.as_bytes()));
    let names: HashSet<Vec<u8>> = names.collect();
    let has_accents = names.iter().any(|name| !name.is_ascii());
    let can_be_same = |name: &&[u8]| {
        let name = in_capitals(name);
        names.contains(&name) || has_accents && !name.is_ascii()
    };
    let files = files.split(|byte| *byte == 0).filter(can_be_same);
    let known = files.filter_map(RepoPath::new);
    let known = known.filter_map(|path| Some((only_file(folder, &path)?, path)));
    let known: HashMap<(u64, u64), RepoPath> = known.collect();
    if known.is_empty() {
        return HashSet::new();
    }
    let is_second = |path: &&RepoPath| {
        let known = only_file(folder, path).and_then(|file| known.get(&file));
        // A link can have taken the place of a folder that has moved.
        known.is_some_and(|known| !is_beyond_a_link(folder, known))
    };
    new.filter(is_second).cloned().collect()
}

/// `ß` and `ss` both become `SS`. Of the letters that a disk can take for plain ones, none stays outside of ASCII.
fn in_capitals(name: &[u8]) -> Vec<u8> {
    match str::from_utf8(name) {
        Ok(name) if !name.is_ascii() => name.to_lowercase().to_uppercase().into_bytes(),
        _ => name.to_ascii_uppercase(),
    }
}

/// What tells a file from all others. Nothing, if it can stand in several places.
fn only_file(folder: &Path, path: &RepoPath) -> Option<(u64, u64)> {
    let about = folder.join(path.as_path()).symlink_metadata().ok()?;
    (about.nlink() == 1).then(|| (about.dev(), about.ino()))
}

/// Where the folders around a file end.
fn ends(file: &[u8]) -> impl Iterator<Item = usize> + '_ {
    let letters = file.iter().enumerate();
    letters.filter_map(|(at, letter)| (*letter == b'/').then_some(at))
}
