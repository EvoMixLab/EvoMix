use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags};
use tokio::task::spawn_blocking;

/// In bytes. The files in which Git names another folder hold only its path.
const LONGEST_LINK: u64 = 8 * 1024;

/// What a snapshot looks at: a repository, or the folder itself if it is in none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub folder: PathBuf,
    pub git: Option<GitFolder>,
}

/// Where a repository keeps everything that is not a file of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitFolder {
    /// What belongs to this folder alone, such as its index and its last commit.
    pub own: PathBuf,
    /// What it shares with its linked worktrees, such as the contents.
    pub common: PathBuf,
}

/// What an agent works in. Nobody looks at the last three, because they hold far too much.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Around {
    Root(Root),
    Home,
    AboveHome,
    Disk,
}

/// What to look at when an agent works in this folder.
pub async fn root_around(folder: &Path, home: &Path) -> io::Result<Around> {
    let (folder, home) = (folder.to_owned(), home.to_owned());
    spawn_blocking(move || around(&folder, &home)).await?
}

/// The repository in this folder, if there is one.
pub async fn repository_in(folder: &Path) -> io::Result<Option<GitFolder>> {
    let folder = folder.to_owned();
    spawn_blocking(move || repository(&folder)).await?
}

fn around(folder: &Path, home: &Path) -> io::Result<Around> {
    let folder = fs::canonicalize(folder)?;
    let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_owned());
    let mut from_home = home.ancestors().filter_map(identity);
    let (home, above) = (from_home.next(), from_home.collect::<Vec<_>>());
    if identity(&folder) == home {
        return Ok(Around::Home);
    }
    for root in folder.ancestors() {
        let this = identity(root);
        if this == home || this.is_some_and(|this| above.contains(&this)) {
            break;
        }
        let git = match repository(root) {
            // Git, too, goes on if it cannot look into one around the folder.
            Err(_) if root != folder => None,
            git => git?,
        };
        if git.is_some() {
            let folder = root.to_owned();
            return Ok(Around::Root(Root { folder, git }));
        }
    }
    if is_disk(&folder)? {
        return Ok(Around::Disk);
    }
    if identity(&folder).is_some_and(|this| above.contains(&this)) {
        return Ok(Around::AboveHome);
    }
    Ok(Around::Root(Root { folder, git: None }))
}

/// The same for all names of a folder. There can be several that are no links, because most disks of
/// macOS do not tell capitals apart.
fn identity(folder: &Path) -> Option<(u64, u64)> {
    let about = fs::metadata(folder).ok()?;
    Some((about.dev(), about.ino()))
}

/// Whether a disk begins here. On macOS many folders belong to another volume than the one around
/// them, such as `/usr/local`, and are no disks.
#[cfg(target_os = "macos")]
fn is_disk(folder: &Path) -> io::Result<bool> {
    let mounted = rustix::fs::statfs(folder)?.f_mntonname;
    let mounted = mounted.iter().map(|letter| letter.cast_unsigned());
    let name = mounted.take_while(|letter| *letter != 0);
    Ok(name.eq(folder.as_os_str().as_bytes().iter().copied()))
}

#[cfg(not(target_os = "macos"))]
fn is_disk(folder: &Path) -> io::Result<bool> {
    let Some(around) = folder.parent() else {
        return Ok(true);
    };
    Ok(fs::metadata(folder)?.dev() != fs::metadata(around)?.dev())
}

fn repository(folder: &Path) -> io::Result<Option<GitFolder>> {
    let place = folder.join(".git");
    repository_at(&place, folder).map_err(|error| {
        let place = place.display();
        io::Error::new(error.kind(), format!("{place}: {error}"))
    })
}

fn repository_at(place: &Path, folder: &Path) -> io::Result<Option<GitFolder>> {
    let own = match fs::metadata(place) {
        Ok(about) if about.is_dir() => place.to_owned(),
        Ok(about) if about.is_file() => match link_in(place)?.strip_prefix(b"gitdir: ") {
            Some(path) => folder.join(OsString::from_vec(path.to_vec())),
            None => return Ok(None),
        },
        Ok(_) => return Ok(None),
        Err(error) => return if_missing(error, None),
    };
    let common = match link_in(&own.join("commondir")) {
        Ok(path) => own.join(OsString::from_vec(path)),
        Err(error) => if_missing(error, own.clone())?,
    };
    // Git also asks for these three before it believes that this is a repository.
    let has = |name| common.join(name).is_dir();
    if !is_head(&own.join("HEAD")) || !has("objects") || !has("refs") {
        return Ok(None);
    }
    Ok(Some(GitFolder {
        own: fs::canonicalize(own)?,
        common: fs::canonicalize(common)?,
    }))
}

/// Whether this names a branch, or a commit.
fn is_head(place: &Path) -> bool {
    if let Ok(branch) = fs::read_link(place) {
        return branch.as_os_str().as_bytes().starts_with(b"refs/");
    }
    let Ok(head) = link_in(place) else {
        return false;
    };
    match head.strip_prefix(b"ref:") {
        Some(branch) => branch.trim_ascii_start().starts_with(b"refs/"),
        None => head
            .first_chunk::<40>()
            .is_some_and(|name| name.iter().all(u8::is_ascii_hexdigit)),
    }
}

/// Only an error that says more than that nothing is there stays one.
fn if_missing<T>(error: io::Error, instead: T) -> io::Result<T> {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => Ok(instead),
        _ => Err(error),
    }
}

fn link_in(path: &Path) -> io::Result<Vec<u8>> {
    let mut link = Vec::new();
    open(path)?.take(LONGEST_LINK).read_to_end(&mut link)?;
    while link.ends_with(b"\n") || link.ends_with(b"\r") {
        link.pop();
    }
    Ok(link)
}

/// Does not wait, because somebody can put a pipe in the place of any file.
pub(super) fn open(path: &Path) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    Ok(rustix::fs::open(path, flags, Mode::empty())?.into())
}
