//! Following Claude Code's transcript file: it is read only from where the last read ended.

mod watch;

#[cfg(test)]
mod tests;

use std::io::{self, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::claude_pty::lines::LineBuffer;

/// How much of the file is read at once.
const CHUNK: usize = 64 * 1024;

/// Follows one transcript file, waiting for what is appended to it.
pub(crate) struct Follower {
    path: PathBuf,
    watcher: watch::Watcher,
    open: Option<Open>,
    expected: Option<u64>,
    lines: LineBuffer,
    buffer: Vec<u8>,
    read_bytes: u64,
}

struct Open {
    file: File,
    inode: u64,
}

impl Follower {
    /// Follows `path` from `offset` bytes on. `inode` is the file that held those bytes when the
    /// offset was taken, or `None` when there was no file yet; an offset without its inode is an
    /// error. A file that is missing, that is another file than `inode`, or that holds fewer bytes
    /// than `offset` is an error, and so is a file that is later replaced or cut below the rows
    /// already read: the rows after the offset are not the ones the follower was reading.
    pub(crate) async fn new(path: &Path, offset: u64, inode: Option<u64>) -> io::Result<Self> {
        if offset > 0 && inode.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a transcript offset needs the inode of the file it was read from",
            ));
        }
        let folder = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the transcript path has no folder",
            )
        })?;
        let mut follower = Self {
            path: path.to_path_buf(),
            watcher: watch::Watcher::new(folder).await?,
            open: None,
            expected: inode,
            lines: LineBuffer::starting_at(offset),
            buffer: vec![0_u8; CHUNK],
            read_bytes: 0,
        };
        follower.refresh().await?;
        Ok(follower)
    }

    /// Waits until the file gained a complete line, and returns the lines that are complete now.
    pub(crate) async fn next_lines(&mut self) -> io::Result<Vec<Vec<u8>>> {
        loop {
            self.refresh().await?;
            let lines = self.read_once().await?;
            if !lines.is_empty() {
                return Ok(lines);
            }
            self.watcher.wait().await?;
        }
    }

    /// Reads whatever the file holds right now, without waiting.
    pub(crate) async fn drain(&mut self) -> io::Result<Vec<Vec<u8>>> {
        self.refresh().await?;
        let mut all = Vec::new();
        loop {
            let lines = self.read_once().await?;
            if lines.is_empty() {
                return Ok(all);
            }
            all.extend(lines);
        }
    }

    /// How many bytes were read from the file so far, to see that nothing is read twice.
    #[cfg(test)]
    pub(crate) fn read_bytes(&self) -> u64 {
        self.read_bytes
    }

    /// Opens the file when it appeared, and checks that it is the file the offset belongs to and
    /// goes on where the last read ended. A file that is missing, replaced or cut below the rows
    /// already read is an error.
    async fn refresh(&mut self) -> io::Result<()> {
        match tokio::fs::metadata(&self.path).await {
            Ok(meta) => {
                if self
                    .open
                    .as_ref()
                    .is_some_and(|open| open.inode == meta.ino())
                    && meta.len() >= self.lines.offset()
                {
                    return Ok(());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && self.open.is_none() => {
                if self.expected.is_some() || self.lines.offset() > 0 {
                    return Err(unreadable("the transcript file is missing"));
                }
                // The folder stays watched, so a file that comes back wakes the follower; a new
                // watch built here could lose the event of a file created meanwhile.
                return folder_exists(&self.path).await;
            }
            Err(error) => return Err(error),
        }
        // Inode and length come from the handle that is read: the path may name another file by
        // the time it is opened.
        let file = File::open(&self.path).await?;
        let meta = file.metadata().await?;
        let inode = meta.ino();
        let known = self.open.as_ref().map(|open| open.inode).or(self.expected);
        if known.is_some_and(|known| known != inode) {
            return Err(unreadable("the transcript file was replaced"));
        }
        if meta.len() < self.lines.offset() {
            return Err(unreadable(
                "the transcript file is shorter than the rows already read",
            ));
        }
        if self.open.is_none() {
            self.watcher.set_file(&self.path).await?;
        }
        self.open = Some(Open { file, inode });
        Ok(())
    }

    /// Reads chunks from where the last read ended until a line is complete or the file ends, and
    /// returns the lines that became complete.
    async fn read_once(&mut self) -> io::Result<Vec<Vec<u8>>> {
        let Self {
            open,
            lines,
            buffer,
            read_bytes,
            ..
        } = self;
        let Some(open) = open.as_mut() else {
            return Ok(Vec::new());
        };
        loop {
            open.file.seek(SeekFrom::Start(lines.offset())).await?;
            let count = open.file.read(&mut buffer[..]).await?;
            if count == 0 {
                return Ok(Vec::new());
            }
            *read_bytes += count as u64;
            let completed = lines.push(&buffer[..count]);
            if !completed.is_empty() {
                return Ok(completed);
            }
        }
    }
}

/// A transcript the follower cannot go on with; the session reports it as unreadable.
fn unreadable(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

/// A file that has not appeared yet is waited for while its folder exists: a folder that is gone
/// is an error, because the file cannot come back.
async fn folder_exists(path: &Path) -> io::Result<()> {
    let folder = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the transcript path has no folder",
        )
    })?;
    tokio::fs::metadata(folder).await?;
    Ok(())
}
