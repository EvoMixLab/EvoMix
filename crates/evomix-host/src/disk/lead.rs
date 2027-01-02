//! Where a path really leads. A symbolic link on the way changes the place. A part that does not
//! exist yet still has a place: the existing part is resolved, and the rest is added as it is.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// How many links are followed before the search gives up, as the system does.
const LINKS: usize = 40;

/// The folder of a session, with the place where it really is.
pub(super) struct Session {
    pub(super) folder: PathBuf,
    pub(super) real: PathBuf,
}

/// Where a path really is, and what the person would see about it.
pub(super) struct Location {
    pub(super) real: PathBuf,
    /// Set only if a symbolic link is on the way, and the path really leads somewhere else.
    pub(super) leads_to: Option<String>,
    pub(super) is_outside: bool,
}

impl Session {
    pub(super) fn new(folder: &Path) -> Result<Self, String> {
        let real = real_path(folder).map_err(|error| lookup_error(folder, &error))?;
        Ok(Self {
            folder: folder.to_path_buf(),
            real,
        })
    }

    /// Where a path leads. A relative path is relative to the folder of the session.
    pub(super) fn locate(&self, path: &str) -> Result<Location, String> {
        let absolute = absolute(&self.folder, path);
        let real = real_path(&absolute).map_err(|error| lookup_error(&absolute, &error))?;
        let leads_to = (real != normalize(&absolute)).then(|| real.to_string_lossy().into_owned());
        let is_outside = !real.starts_with(&self.real);
        Ok(Location {
            real,
            leads_to,
            is_outside,
        })
    }
}

fn lookup_error(path: &Path, error: &io::Error) -> String {
    format!(
        "EvoMix could not look up {} on your disk ({error})",
        path.display()
    )
}

fn absolute(folder: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        folder.join(path)
    }
}

/// The path with every link on the way followed. A part that does not exist is added as it is,
/// except that a dangling link is followed, because a file created through it goes to its target.
pub(super) fn real_path(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    let mut rest: Vec<OsString> = Vec::new();
    for _ in 0..LINKS {
        match fs::canonicalize(&current) {
            Ok(found) => return Ok(add(found, &rest)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Some(target) = dangling_target(&current)? {
                    current = target;
                    continue;
                }
                let (Some(parent), Some(name)) = (current.parent(), current.file_name()) else {
                    return Err(error);
                };
                rest.push(name.to_os_string());
                current = parent.to_path_buf();
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("too many links on the way"))
}

/// Where a link leads, if the path is a link and its target does not exist.
fn dangling_target(path: &Path) -> io::Result<Option<PathBuf>> {
    let is_link =
        fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink());
    if !is_link {
        return Ok(None);
    }
    let target = fs::read_link(path)?;
    if target.is_absolute() {
        return Ok(Some(target));
    }
    let parent = path.parent().unwrap_or(Path::new("/"));
    Ok(Some(parent.join(target)))
}

/// Adds the parts that did not exist, in their order, taking `..` and `.` by their meaning.
fn add(mut found: PathBuf, rest: &[OsString]) -> PathBuf {
    for part in rest.iter().rev() {
        match part.to_str() {
            Some("..") => {
                found.pop();
            }
            Some(".") => {}
            _ => found.push(part),
        }
    }
    found
}

/// The path with `.` and `..` taken by their meaning, without looking at the disk.
pub(super) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}
