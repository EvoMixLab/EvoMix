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
    lines: LineBuffer,
    buffer: Vec<u8>,
    read_bytes: u64,
}

struct Open {
    file: File,
    inode: u64,
}

impl Follower {
    /// Follows `path` from `offset` bytes on; a missing file is waited for, a replaced or shorter one is read from its start.
    pub(crate) async fn new(path: &Path, offset: u64) -> io::Result<Self> {
        let folder = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the transcript path has no folder",
            )
        })?;
        let mut follower = Self {
            path: path.to_path_buf(),
            watcher: watch::Watcher::new(folder)?,
            open: None,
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

    /// Opens the file when it appeared or was replaced, and lets go of it when it is gone.
    async fn refresh(&mut self) -> io::Result<()> {
        match tokio::fs::metadata(&self.path).await {
            Ok(meta) => {
                let inode = meta.ino();
                let same = self.open.as_ref().is_some_and(|open| open.inode == inode);
                if same && meta.len() >= self.lines.offset() {
                    return Ok(());
                }
                let file = File::open(&self.path).await?;
                // A replaced or cut file is read from its start; the transcript keeps what was read
                // once. A file opened for the first time keeps the offset it was given.
                if meta.len() < self.lines.offset() || (self.open.is_some() && !same) {
                    self.lines = LineBuffer::starting_at(0);
                }
                self.open = Some(Open { file, inode });
                if !same {
                    self.watcher.set_file(Some(&self.path))?;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // The folder stays watched, so a file that comes back wakes the follower; a new
                // watch built here could lose the event of a file created meanwhile.
                self.open = None;
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// Reads one chunk from where the last read ended and returns the lines it completes.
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
        open.file.seek(SeekFrom::Start(lines.offset())).await?;
        let count = open.file.read(&mut buffer[..]).await?;
        if count == 0 {
            return Ok(Vec::new());
        }
        *read_bytes += count as u64;
        Ok(lines.push(&buffer[..count]))
    }
}
