//! Where a path really leads. A symbolic link on the way changes the place. A part that does not
//! exist yet still has a place: the existing part is resolved, and the rest is added as it is.
//! Some places are declined before anything is looked up there.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// How many links are followed before the search gives up, as the system does.
const LINKS: usize = 40;

/// The folder of a session, with the place where it really is.
pub(super) struct Session {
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
        Ok(Self {
            real: real_path(folder)?,
        })
    }

    /// Where a path leads. A relative path is taken from the real place of the folder, so a link
    /// above the folder is not a link on the way.
    pub(super) fn locate(&self, path: &str) -> Result<Location, String> {
        if has_blank_end(path) {
            return Err(blank_end(path));
        }
        let absolute = absolute(&self.real, path);
        let real = real_path(&absolute)?;
        let shown = real.to_string_lossy();
        if has_blank_end(&shown) {
            return Err(blank_end(&shown));
        }
        let leads_to = (real != normalize(&absolute)).then(|| shown.into_owned());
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

fn blank_end(path: &str) -> String {
    format!(
        "the path {path:?} has a blank at one of its ends, so it does not show which file it is"
    )
}

fn circle(path: &Path) -> String {
    format!(
        "the links on the way to {} lead in a circle",
        path.display()
    )
}

/// A blank at an end of a path is not seen, so the path does not show which file it is.
fn has_blank_end(path: &str) -> bool {
    path.starts_with(char::is_whitespace) || path.ends_with(char::is_whitespace)
}

fn absolute(folder: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        folder.join(path)
    }
}

/// The path with every link on the way followed, and a part that does not exist added as it is.
/// Each part is looked at in turn, so a declined place is never looked up.
fn real_path(path: &Path) -> Result<PathBuf, String> {
    let mut pending = reversed(path);
    let mut place = PathBuf::new();
    let mut links = 0;
    while let Some(part) = pending.pop() {
        match part.to_str() {
            Some(".") => {}
            Some("..") => {
                place.pop();
            }
            _ => {
                let next = place.join(&part);
                declined(&next)?;
                match fs::symlink_metadata(&next) {
                    Ok(metadata) if metadata.file_type().is_symlink() => {
                        links += 1;
                        if links > LINKS {
                            return Err(circle(path));
                        }
                        pending.extend(reversed(&link_target(&next)?));
                    }
                    Ok(_) => place = next,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => place = next,
                    Err(error) => return Err(lookup_error(&next, &error)),
                }
            }
        }
    }
    Ok(place)
}

fn link_target(link: &Path) -> Result<PathBuf, String> {
    fs::read_link(link).map_err(|error| lookup_error(link, &error))
}

/// The parts of a path, last part first, so that the first part is taken from the end.
fn reversed(path: &Path) -> Vec<OsString> {
    path.components()
        .rev()
        .map(|part| part.as_os_str().to_os_string())
        .collect()
}

/// Why a place must not be looked up. Looking below `/net` can already reach another computer, and
/// the other names of macOS do not say which file they are.
fn declined(place: &Path) -> Result<(), String> {
    if place.starts_with("/net") {
        return Err(format!(
            "the path leads to {}, where looking can reach another computer",
            place.display()
        ));
    }
    if ["/.vol", "/proc/self", "/dev/fd"]
        .iter()
        .any(|name| place.starts_with(name))
    {
        return Err(format!(
            "the path leads to {}, which does not say which file it is",
            place.display()
        ));
    }
    Ok(())
}

/// The path with `.` and `..` taken by their meaning, without looking at the disk.
fn normalize(path: &Path) -> PathBuf {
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
