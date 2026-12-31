//! Watching a folder and a file in it with kqueue.

use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::event::kqueue::{self, Event, EventFilter, EventFlags, VnodeEvents};
use rustix::fd::OwnedFd;
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

/// What is waited for: writes, growth, a rename, a removal and a revoked access.
const WATCHED: VnodeEvents = VnodeEvents::WRITE
    .union(VnodeEvents::EXTEND)
    .union(VnodeEvents::ATTRIBUTES)
    .union(VnodeEvents::RENAME)
    .union(VnodeEvents::DELETE)
    .union(VnodeEvents::REVOKE);

/// Watches a folder, and the file in it that [`Watcher::set_file`] names.
pub(crate) struct Watcher {
    folder: PathBuf,
    queue: AsyncFd<OwnedFd>,
    _folder_file: File,
    _watched_file: Option<File>,
}

impl Watcher {
    /// Watches `folder` for changes to its entries.
    pub(crate) async fn new(folder: &Path) -> io::Result<Self> {
        Self::build(folder, None).await
    }

    /// Also watches `file` for writes and replacement.
    pub(crate) async fn set_file(&mut self, file: &Path) -> io::Result<()> {
        *self = Self::build(&self.folder, Some(file)).await?;
        Ok(())
    }

    /// Waits until the folder or the watched file changed.
    pub(crate) async fn wait(&mut self) -> io::Result<()> {
        loop {
            let mut ready = self.queue.readable().await?;
            ready.clear_ready();
            let mut events = [MaybeUninit::<Event>::uninit(); 16];
            let (arrived, _) = apply(self.queue.get_ref(), &[], &mut events)?;
            if !arrived.is_empty() {
                return Ok(());
            }
        }
    }

    async fn build(folder: &Path, file: Option<&Path>) -> io::Result<Self> {
        let folder_file = open_file(folder).await?;
        let watched_file = match file {
            Some(path) => Some(open_file(path).await?),
            None => None,
        };
        let queue = kqueue::kqueue()?;
        let mut changes = vec![vnode(&folder_file)];
        if let Some(watched) = &watched_file {
            changes.push(vnode(watched));
        }
        let mut events = [MaybeUninit::<Event>::uninit(); 4];
        let (arrived, _) = apply(&queue, &changes, &mut events)?;
        for event in arrived.iter() {
            // A change the queue refused comes back as an event that carries the error number.
            if event.flags().contains(EventFlags::ERROR) {
                return Err(io::Error::from_raw_os_error(event.data() as i32));
            }
        }
        let queue = register(queue)?;
        Ok(Self {
            folder: folder.to_path_buf(),
            queue,
            _folder_file: folder_file,
            _watched_file: watched_file,
        })
    }
}

/// Opens `path` without holding a worker thread while the file system answers.
async fn open_file(path: &Path) -> io::Result<File> {
    Ok(tokio::fs::File::open(path).await?.into_std().await)
}

/// Registers the queue for reading only: macOS refuses a write filter on a kqueue descriptor.
#[expect(
    unsafe_code,
    reason = "AsyncFd only exposes registering both interests as safe"
)]
fn register(queue: OwnedFd) -> io::Result<AsyncFd<OwnedFd>> {
    // SAFETY: the queue is owned by the AsyncFd and stays open until it is dropped.
    unsafe { AsyncFd::register_with_interest(queue, Interest::READABLE) }.map_err(io::Error::from)
}

fn vnode(file: &File) -> Event {
    Event::new(
        EventFilter::Vnode {
            vnode: file.as_raw_fd(),
            flags: WATCHED,
        },
        EventFlags::ADD | EventFlags::CLEAR,
        std::ptr::null_mut(),
    )
}

#[expect(unsafe_code, reason = "kevent reads the changelist's descriptors")]
fn apply<'a>(
    queue: &OwnedFd,
    changes: &[Event],
    events: &'a mut [MaybeUninit<Event>],
) -> io::Result<(&'a mut [Event], &'a mut [MaybeUninit<Event>])> {
    // SAFETY: the callers keep every descriptor the changelist names open while the queue lives.
    unsafe { kqueue::kevent(queue, changes, events, Some(Duration::ZERO)) }.map_err(io::Error::from)
}
