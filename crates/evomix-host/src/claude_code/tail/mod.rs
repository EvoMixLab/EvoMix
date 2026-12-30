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
    start_offset: u64,
    buffer: Vec<u8>,
    read_bytes: u64,
}

struct Open {
    file: File,
    inode: u64,
}

impl Follower {
    /// Follows `path` from `offset` bytes on; a missing file is waited for, a replaced or cut file is read from its start.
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
            start_offset: offset,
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

    /// Opens the file when it appeared or was replaced. A file that was read and is gone is an
    /// error: the transcript can no longer be read.
    async fn refresh(&mut self) -> io::Result<()> {
        match tokio::fs::metadata(&self.path).await {
            Ok(meta) => {
                let same = self
                    .open
                    .as_ref()
                    .is_some_and(|open| open.inode == meta.ino());
                if same && meta.len() >= self.lines.offset() {
                    return Ok(());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if self.open.is_some() {
                    return Err(error);
                }
                // The folder stays watched, so a file that comes back wakes the follower; a new
                // watch built here could lose the event of a file created meanwhile.
                return Ok(());
            }
            Err(error) => return Err(error),
        }
        // Inode and length come from the handle that is read: the path may name another file by
        // the time it is opened.
        let file = File::open(&self.path).await?;
        let meta = file.metadata().await?;
        let inode = meta.ino();
        let same = self.open.as_ref().is_some_and(|open| open.inode == inode);
        if same && meta.len() >= self.lines.offset() {
            return Ok(());
        }
        // A replaced file is read from its start, and so is a file that was cut below where it
        // was read from; the transcript keeps what was read once. A follower started at an offset
        // waits for the file to grow past it instead of reading earlier rows again.
        let cut = meta.len() < self.lines.offset() && self.lines.offset() > self.start_offset;
        if self.open.is_some() && (!same || cut) {
            self.lines = LineBuffer::starting_at(0);
        }
        if !same {
            self.watcher.set_file(Some(&self.path))?;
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
