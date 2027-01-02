use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use unicode_normalization::UnicodeNormalization;

use super::look::{Seen, is_beyond_a_link};
use crate::changes::RepoPath;
use crate::changes::settings::{Number, number};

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
    let place = |file: &[u8]| folder.join(OsStr::from_bytes(file));
    let around = |file: &[u8]| place(file).parent().and_then(number);
    let mut places: HashMap<Number, HashMap<Number, Vec<&RepoPath>>> = HashMap::new();
    for (path, _) in new {
        let file = path.as_bytes();
        if let (Some(around), Some(file)) = (around(file), number(&place(file))) {
            let names = places.entry(around).or_default().entry(file);
            names.or_default().push(path);
        }
    }
    let (mut last, mut beside) = (None, None);
    let second = files.split(|byte| *byte == 0).filter_map(|file| {
        let name = &file[..ends(file).last().unwrap_or(0)];
        if last != Some(name) {
            last = Some(name);
            beside = around(file).and_then(|around| places.get(&around));
        }
        let names = beside?.get(&number(&place(file))?)?;
        let known = RepoPath::new(file)?;
        let mut names = names.iter().filter(|name| are_one(folder, [&known, name]));
        // A link can have taken the place of a folder that has moved.
        let second = names.next().filter(|_| !is_beyond_a_link(folder, &known));
        second.map(|name| (*name).clone())
    });
    second.collect()
}

/// Whether two names in one folder that lead to the same file are one name, which has changed only in how it is
/// written. Otherwise the file has both, and the folder lists both, maybe in yet another way.
fn are_one(folder: &Path, paths: [&RepoPath; 2]) -> bool {
    let place = folder.join(paths[1].as_path());
    let about = place.symlink_metadata();
    if about.is_ok_and(|about| about.nlink() == 1) {
        return true;
    }
    let [known, new] = paths.map(|path| path.as_path().file_name().map(folded));
    let file = number(&place);
    let listed = place.parent().and_then(|around| around.read_dir().ok());
    let listed = listed.into_iter().flatten().flatten();
    let names = listed.filter(|entry| number(&entry.path()) == file);
    let names: Vec<_> = names
        .map(|entry| Some(folded(&entry.file_name())))
        .collect();
    let same = names.iter().filter(|name| **name == new);
    names.len() == 1 || (known == new && same.count() == 1)
}

/// What all spellings of a name have in common.
fn folded(name: &OsStr) -> String {
    let name = name.to_string_lossy();
    let large = name.nfd().flat_map(char::to_uppercase);
    large.flat_map(char::to_lowercase).collect()
}

/// Where the folders around a file end.
fn ends(file: &[u8]) -> impl Iterator<Item = usize> + '_ {
    let letters = file.iter().enumerate();
    letters.filter_map(|(at, letter)| (*letter == b'/').then_some(at))
}
