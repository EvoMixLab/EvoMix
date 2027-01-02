use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;
use tokio::task::spawn_blocking;

/// In bytes. The files in which Git names another folder hold only its path.
const LONGEST_LINK: u64 = 8 * 1024;

/// How many links one path may have. Linux takes no more, either.
const MOST_LINKS: usize = 40;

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
    let here = identity(&folder);
    if here == home {
        return Ok(Around::Home);
    }
    let disk = |place: Option<(u64, u64)>| place.map(|(disk, _)| disk);
    for root in folder.ancestors() {
        let this = identity(root);
        // Git, too, stops at the border of a disk.
        if this == home
            || this.is_some_and(|this| above.contains(&this))
            || disk(this) != disk(here)
        {
            break;
        }
        let git = match repository(root) {
            Err(error) if root != folder && is_closed(root, &error) => None,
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
    if here.is_some_and(|this| above.contains(&this)) {
        return Ok(Around::AboveHome);
    }
    Ok(Around::Root(Root { folder, git: None }))
}

/// The same for all names of a folder. There can be several that are no links, because most disks of
/// macOS do not tell capitals apart.
pub(super) fn identity(folder: &Path) -> Option<(u64, u64)> {
    let about = fs::metadata(folder).ok()?;
    Some((about.dev(), about.ino()))
}

/// Whether nobody lets this person into the `.git` here. From such a folder, but not from such a file, Git
/// goes on to the folders around.
fn is_closed(root: &Path, error: &io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied && root.join(".git").is_dir()
}

/// Whether the way to this leads through the folder, be it only to a link that stands there.
pub(super) fn leads_through(place: &Path, folder: &Path) -> io::Result<bool> {
    let Some(folder) = identity(folder) else {
        return Ok(false);
    };
    let (mut here, mut links) = (PathBuf::new(), 0);
    let mut ahead = steps(place);
    while let Some(step) = ahead.pop() {
        here.push(step);
        if identity(&here) == Some(folder) {
            return Ok(true);
        }
        if let Ok(link) = fs::read_link(&here) {
            links += 1;
            if links > MOST_LINKS {
                return Err(Errno::LOOP.into());
            }
            here.pop();
            ahead.extend(steps(&link));
        }
    }
    Ok(false)
}

/// The names in a path, the first one at the end.
fn steps(path: &Path) -> Vec<PathBuf> {
    path.iter().rev().map(PathBuf::from).collect()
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
    let about = match fs::metadata(place) {
        Ok(about) => about,
        Err(error) => return if_missing(error, None),
    };
    if about.is_dir() {
        return git_folder(place);
    }
    if !about.is_file() {
        return Ok(None);
    }
    let link = link_in(place)?;
    let path = link.strip_prefix(b"gitdir: ");
    let path = path.ok_or_else(|| io::Error::other("it does not name a folder"))?;
    let own = folder.join(OsStr::from_bytes(path));
    let name = own.display();
    match git_folder(&own) {
        Ok(Some(git)) => Ok(Some(git)),
        Ok(None) => Err(io::Error::other(format!("{name} is no repository"))),
        Err(error) => Err(io::Error::new(error.kind(), format!("{name}: {error}"))),
    }
}

fn git_folder(own: &Path) -> io::Result<Option<GitFolder>> {
    let common = match link_in(&own.join("commondir")) {
        Ok(path) => own.join(OsString::from_vec(path)),
        Err(error) => if_missing(error, own.to_owned())?,
    };
    // Git also asks for these three before it believes that this is a repository.
    let has = |name| common.join(name).is_dir();
    if !is_head(&own.join("HEAD"))? || !has("objects") || !has("refs") {
        return Ok(None);
    }
    Ok(Some(GitFolder {
        own: fs::canonicalize(own)?,
        common: fs::canonicalize(common)?,
    }))
}

/// Whether this names a branch, or a commit.
fn is_head(place: &Path) -> io::Result<bool> {
    if let Ok(branch) = fs::read_link(place) {
        return Ok(branch.as_os_str().as_bytes().starts_with(b"refs/"));
    }
    let head = match link_in(place) {
        Ok(head) => head,
        Err(error) => return if_missing(error, false),
    };
    Ok(match head.strip_prefix(b"ref:") {
        Some(branch) => branch.trim_ascii_start().starts_with(b"refs/"),
        None => head
            .first_chunk::<40>()
            .is_some_and(|name| name.iter().all(u8::is_ascii_hexdigit)),
    })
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
