//! Watching a folder and a file in it with inotify.

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use rustix::io::Errno;
use tokio::io::unix::AsyncFd;

/// What the folder reports: entries created, changed, renamed or removed, and the folder itself.
const FOLDER_EVENTS: WatchFlags = WatchFlags::CREATE
    .union(WatchFlags::DELETE)
    .union(WatchFlags::MODIFY)
    .union(WatchFlags::CLOSE_WRITE)
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::ATTRIB)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF);

/// What the watched file reports: writes, a replacement and a removal.
const FILE_EVENTS: WatchFlags = WatchFlags::MODIFY
    .union(WatchFlags::CLOSE_WRITE)
    .union(WatchFlags::ATTRIB)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF);

/// Watches a folder, and the file in it that [`Watcher::set_file`] names.
pub(crate) struct Watcher {
    folder: PathBuf,
    queue: AsyncFd<OwnedFd>,
    _file_watch: Option<i32>,
}

impl Watcher {
    /// Watches `folder` for changes to its entries.
    pub(crate) fn new(folder: &Path) -> io::Result<Self> {
        Self::build(folder, None)
    }

    /// Also watches `file` for writes and replacement, or stops watching a file for `None`.
    pub(crate) fn set_file(&mut self, file: Option<&Path>) -> io::Result<()> {
        *self = Self::build(&self.folder, file)?;
        Ok(())
    }

    /// Waits until the folder or the watched file changed.
    pub(crate) async fn wait(&mut self) -> io::Result<()> {
        loop {
            let mut ready = self.queue.readable().await?;
            ready.clear_ready();
            let mut buffer = [MaybeUninit::uninit(); 4096];
            let mut reader = inotify::Reader::new(self.queue.get_ref(), &mut buffer);
            let mut changed = false;
            loop {
                match reader.next() {
                    Ok(_event) => changed = true,
                    Err(Errno::WOULDBLOCK) => break,
                    Err(error) => return Err(error.into()),
                }
            }
            if changed {
                return Ok(());
            }
        }
    }

    #[expect(
        unsafe_code,
        reason = "AsyncFd takes the descriptor's lifetime as a promise"
    )]
    fn build(folder: &Path, file: Option<&Path>) -> io::Result<Self> {
        let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        inotify::add_watch(&fd, folder, FOLDER_EVENTS)?;
        let file_watch = match file {
            Some(path) => Some(inotify::add_watch(&fd, path, FILE_EVENTS)?),
            None => None,
        };
        // SAFETY: the descriptor is owned by the AsyncFd and never closed while it lives.
        let queue = unsafe { AsyncFd::register(fd) }?;
        Ok(Self {
            folder: folder.to_path_buf(),
            queue,
            _file_watch: file_watch,
        })
    }
}
