use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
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

/// Deletes what a Git that was ended in the middle of its work has left in these folders of contents. It never
/// looks at that again.
pub(super) fn remove_unfinished(contents: &[PathBuf]) -> io::Result<()> {
    let is_unfinished = |entry: &DirEntry| entry.file_name().as_bytes().starts_with(b"tmp_");
    for folder in contents {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if is_unfinished(&entry) {
                fs::remove_dir_all(entry.path())?;
                continue;
            }
            for file in fs::read_dir(entry.path())? {
                let file = file?;
                if is_unfinished(&file) {
                    remove_if_there(&file.path())?;
                }
            }
        }
    }
    Ok(())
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
