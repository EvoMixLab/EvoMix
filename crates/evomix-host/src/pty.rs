//! The terminal an agent runs in: the host keeps the master, the slave goes to the watcher.

use std::io;
use std::os::fd::OwnedFd;

use rustix::fs::{Mode, OFlags, fcntl_getfl, fcntl_setfl, open};
use rustix::io::{Errno, read, write};
#[cfg(target_os = "macos")]
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, Winsize, tcgetattr, tcsetwinsize};
use tokio::io::unix::AsyncFd;

/// The most a single write to the terminal takes: the kernel's buffer is small, so a larger write
/// would only be cut short.
const CHUNK: usize = 4096;

/// The host's end of an agent's terminal. The slave side goes to the watcher as its standard output.
pub struct Pty {
    master: AsyncFd<OwnedFd>,
}

impl Pty {
    /// Opens a terminal of `rows` by `cols`. Neither end can become this program's controlling
    /// terminal, and the master is non-blocking.
    pub fn open(rows: u16, cols: u16) -> io::Result<(Self, OwnedFd)> {
        // macOS cannot pass CLOEXEC to openpt.
        #[cfg(target_os = "linux")]
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
        #[cfg(target_os = "macos")]
        let master = {
            let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
            fcntl_setfd(&master, FdFlags::CLOEXEC)?;
            master
        };
        grantpt(&master)?;
        unlockpt(&master)?;
        let name = ptsname(&master, Vec::new())?;
        let slave = open(
            name.as_c_str(),
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        // macOS refuses the size on the master until the slave is open.
        tcsetwinsize(&master, size(rows, cols))?;
        fcntl_setfl(&master, fcntl_getfl(&master)? | OFlags::NONBLOCK)?;
        // tokio 1.55 deprecates `new` in favour of the unsafe `register`, which `new` calls with
        // the promise that the owned descriptor stays open and the same for the AsyncFd's lifetime.
        #[allow(deprecated)]
        let master = AsyncFd::new(master)?;
        Ok((Self { master }, slave))
    }

    /// Gives the terminal another size. The program hears about it, unless it is the one it has.
    pub fn resize(&self, rows: u16, cols: u16) -> io::Result<()> {
        Ok(tcsetwinsize(self.master.get_ref(), size(rows, cols))?)
    }

    /// Whether the terminal is still in line mode (`ICANON`), where a write longer than a line is
    /// dropped without an error instead of waiting for the reader.
    pub fn in_line_mode(&self) -> io::Result<bool> {
        let attributes = tcgetattr(self.master.get_ref())?;
        Ok(attributes.local_modes.contains(LocalModes::ICANON))
    }

    /// Writes at most one chunk of `bytes` and returns how many it took. Once nobody has the terminal
    /// open any more it has ended, and this fails with `BrokenPipe`, even if a program opens it again.
    pub async fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        let chunk = &bytes[..bytes.len().min(CHUNK)];
        loop {
            let mut guard = self.master.writable().await?;
            // tokio says "ready" forever after the end, so to wait for room would spin.
            if guard.ready().is_write_closed() {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            let attempt =
                guard.try_io(|inner| write(inner.get_ref(), chunk).map_err(io::Error::from));
            match attempt {
                Ok(Ok(count)) => return Ok(count),
                // macOS can say it earlier than tokio.
                Ok(Err(error)) if is_end(&error) => return Err(io::ErrorKind::BrokenPipe.into()),
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(Err(error)) => return Err(error),
                Err(_would_block) => continue,
            }
        }
    }

    /// Writes all of `bytes`, a chunk at a time.
    pub async fn write_all(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let taken = self.write(bytes).await?;
            if taken == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            bytes = &bytes[taken..];
        }
        Ok(())
    }

    /// Waits until there is something to read, or the terminal has ended.
    #[cfg(test)]
    pub(crate) async fn has_output(&self) -> io::Result<()> {
        self.master.readable().await.map(drop)
    }

    /// Reads what the agent wrote, up to `buf.len()` bytes; 0 when the terminal has ended, which is final
    /// as for `write`.
    pub async fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        loop {
            let mut guard = self.master.readable().await?;
            let is_closed = guard.ready().is_read_closed();
            let attempt =
                guard.try_io(|inner| read(inner.get_ref(), &mut *buf).map_err(io::Error::from));
            match attempt {
                Ok(Ok(count)) => return Ok(count),
                // Linux says EIO once the slave side is closed; macOS reads 0.
                Ok(Err(error)) if is_end(&error) => return Ok(0),
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(Err(error)) => return Err(error),
                // Only a program that has opened the terminal again can cause this, and waiting would spin.
                Err(_would_block) if is_closed => return Ok(0),
                Err(_would_block) => continue,
            }
        }
    }
}

fn size(rows: u16, cols: u16) -> Winsize {
    Winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn is_end(error: &io::Error) -> bool {
    error.raw_os_error() == Some(Errno::IO.raw_os_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::io::{FdFlags, fcntl_getfd};

    #[tokio::test]
    async fn the_master_is_non_blocking_and_both_ends_are_close_on_exec() -> io::Result<()> {
        let (pty, slave) = Pty::open(24, 80)?;
        assert!(fcntl_getfl(pty.master.get_ref())?.contains(OFlags::NONBLOCK));
        assert!(fcntl_getfd(pty.master.get_ref())?.contains(FdFlags::CLOEXEC));
        assert!(fcntl_getfd(&slave)?.contains(FdFlags::CLOEXEC));
        Ok(())
    }
}
