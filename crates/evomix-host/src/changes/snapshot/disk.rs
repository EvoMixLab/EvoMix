use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use tokio::task::spawn_blocking;

use crate::changes::GitError;

/// Runs something that waits for the disk. An error names this place if it does not name another one.
pub(super) async fn on_disk<T: Send + 'static>(
    place: &Path,
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, GitError> {
    let done = spawn_blocking(work).await;
    let done = done.unwrap_or_else(|error| Err(error.into()));
    done.map_err(|error| GitError::Disk(named(place, error).to_string()))
}

/// Says which file or folder an error of the system is about.
pub(super) fn named(place: &Path, error: io::Error) -> io::Error {
    if error.get_ref().is_some() {
        return error;
    }
    io::Error::new(error.kind(), format!("{}: {error}", place.display()))
}

pub(super) fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

pub(super) fn remove_if_there(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if !is_missing(&error) => Err(error),
        _ => Ok(()),
    }
}

/// Deletes everything in a folder except this.
pub(super) fn keep_only(folder: &Path, used: Option<&PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let place = entry.path();
        if used == Some(&place) {
            continue;
        }
        // The Finder of macOS leaves files in every folder.
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(place)?;
        } else {
            remove_if_there(&place)?;
        }
    }
    Ok(())
}
