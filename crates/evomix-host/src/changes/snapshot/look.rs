use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::disk::is_missing;
use crate::changes::RepoPath;
use crate::changes::roots::open;

/// What stands at a path.
#[derive(Debug)]
pub(super) enum Seen {
    /// No file and no link. Git takes in nothing else, such as a pipe.
    Nothing,
    Folder,
    /// A link, or a file that somebody can read.
    Content,
    /// Nobody can read it, or a folder on the way.
    Closed,
}

/// What tells a file or a folder from all others, whatever its name is.
pub(super) type Number = (u64, u64);

pub(super) fn number(place: &Path) -> Option<Number> {
    let about = place.symlink_metadata().ok()?;
    Some((about.dev(), about.ino()))
}

/// Whether both are names of the same file.
pub(super) fn are_same(folder: &Path, paths: [&RepoPath; 2]) -> bool {
    let [one, other] = paths.map(|path| number(&folder.join(path.as_path())));
    one.is_some() && one == other
}

pub(super) fn look(folder: &Path, path: &RepoPath) -> Seen {
    let place = folder.join(path.as_path());
    let about = match place.symlink_metadata() {
        Ok(about) => about,
        Err(error) if is_missing(&error) => return Seen::Nothing,
        Err(_) => return Seen::Closed,
    };
    if about.is_dir() {
        return Seen::Folder;
    }
    if about.is_symlink() {
        return Seen::Content;
    }
    if !about.is_file() {
        return Seen::Nothing;
    }
    match open(&place) {
        Ok(_) => Seen::Content,
        Err(error) if is_missing(&error) => Seen::Nothing,
        Err(_) => Seen::Closed,
    }
}

/// Looks where Git has found nothing, because some programs delete a file and then write it again.
pub(super) fn look_again(folder: &Path, path: &RepoPath) -> Seen {
    match look(folder, path) {
        Seen::Nothing => Seen::Nothing,
        _ if is_beyond_a_link(folder, path) => Seen::Nothing,
        seen => seen,
    }
}

/// Whether one of these files is there again.
pub(super) fn is_any_there(folder: &Path, gone: &BTreeSet<RepoPath>) -> bool {
    let mut seen = gone.iter().map(|path| look_again(folder, path));
    seen.any(|seen| matches!(seen, Seen::Content | Seen::Closed))
}

pub(super) fn is_beyond_a_link(folder: &Path, path: &RepoPath) -> bool {
    let around = path.as_path().ancestors().skip(1);
    around
        .filter(|around| !around.as_os_str().is_empty())
        .any(|around| folder.join(around).is_symlink())
}
