use std::path::Path;

use super::disk::is_missing;
use crate::changes::RepoPath;
use crate::changes::roots::open;
use crate::changes::settings::number;

/// What stands at a path.
#[derive(Debug)]
pub(super) enum Seen {
    Nothing,
    /// Something that Git never takes in, such as a pipe.
    Other,
    Folder,
    /// A link, or a file that somebody can read.
    Content,
    /// Nobody can read it, or a folder on the way.
    Closed,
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
        return Seen::Other;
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

/// Those of these files that are there again.
pub(super) fn there_again<'a>(
    folder: &Path,
    gone: impl IntoIterator<Item = &'a RepoPath>,
) -> Vec<RepoPath> {
    let is_there =
        |path: &&RepoPath| matches!(look_again(folder, path), Seen::Content | Seen::Closed);
    gone.into_iter().filter(is_there).cloned().collect()
}

pub(super) fn is_beyond_a_link(folder: &Path, path: &RepoPath) -> bool {
    let around = path.as_path().ancestors().skip(1);
    around
        .filter(|around| !around.as_os_str().is_empty())
        .any(|around| folder.join(around).is_symlink())
}
