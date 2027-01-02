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

/// Whether both are names of the same file.
pub(super) fn are_same(folder: &Path, paths: [&RepoPath; 2]) -> bool {
    let number = |path: &RepoPath| {
        let about = folder.join(path.as_path()).symlink_metadata().ok()?;
        Some((about.dev(), about.ino()))
    };
    let [one, other] = paths.map(number);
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
        // Git has seen already what is in the folder.
        Seen::Folder => Seen::Nothing,
        _ if is_beyond_a_link(folder, path) => Seen::Nothing,
        seen => seen,
    }
}

pub(super) fn is_beyond_a_link(folder: &Path, path: &RepoPath) -> bool {
    let around = path.as_path().ancestors().skip(1);
    around
        .filter(|around| !around.as_os_str().is_empty())
        .any(|around| folder.join(around).is_symlink())
}
