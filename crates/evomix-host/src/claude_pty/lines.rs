//! Cuts the bytes that a transcript gains into lines.

/// The bytes that a file gained since the last read, cut into lines.
#[derive(Default)]
pub struct LineBuffer {
    /// How many bytes have been given to `push`, which is where the next read of the file starts.
    offset: u64,
    /// The start of a line whose newline has not arrived yet.
    partial: Vec<u8>,
}

impl LineBuffer {
    /// A buffer whose file already holds `offset` bytes that were read before, such as the turns
    /// of a session that `--resume` appends to: only the bytes after them are given out.
    pub fn starting_at(offset: u64) -> Self {
        Self {
            offset,
            partial: Vec::new(),
        }
    }

    /// Where the next read of the file starts.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Takes the bytes that the file gained since the last call and returns the lines that are
    /// complete now, without their newline. The rest of a line that is still growing waits here
    /// until the rest of it arrives.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.offset += bytes.len() as u64;
        let mut lines = Vec::new();
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|&byte| byte == b'\n') {
            let (head, tail) = rest.split_at(end);
            let line = if self.partial.is_empty() {
                head.to_vec()
            } else {
                self.partial.extend_from_slice(head);
                std::mem::take(&mut self.partial)
            };
            lines.push(line);
            rest = &tail[1..];
        }
        self.partial.extend_from_slice(rest);
        lines
    }
}

/// What a reader does with a file whose identity it has just looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The same file as before: read the bytes after `offset`.
    Continue { offset: u64 },
    /// Another file than before, or the first one: read it from `offset`.
    Restart { offset: u64 },
}

/// Follows one file by its identity rather than by its name, because Claude Code replaces a
/// transcript by renaming it to `<name>.superseded-<time>` and writing a new file under the name.
#[derive(Default)]
pub struct Follow {
    /// The identity of the file being read and how many of its bytes were read.
    reading: Option<Reading>,
    /// Where the first file is read from: the end of a transcript that a resumed session appends
    /// to.
    start: u64,
}

#[derive(Clone, Copy)]
struct Reading {
    device: u64,
    inode: u64,
    offset: u64,
}

impl Follow {
    /// A follower whose first file is read from `offset`, such as the end of a transcript that a
    /// resumed session appends to.
    pub fn starting_at(offset: u64) -> Self {
        Self {
            reading: None,
            start: offset,
        }
    }

    /// Looks at a file with this device and inode. The same file goes on from where the last read
    /// stopped; another file is read from the start.
    pub fn look(&mut self, device: u64, inode: u64) -> Step {
        match self.reading {
            Some(reading) if reading.device == device && reading.inode == inode => Step::Continue {
                offset: reading.offset,
            },
            _ => {
                let offset = if self.reading.is_none() {
                    self.start
                } else {
                    0
                };
                self.reading = Some(Reading {
                    device,
                    inode,
                    offset,
                });
                Step::Restart { offset }
            }
        }
    }

    /// Records how many bytes of the file were read so far.
    pub fn read(&mut self, offset: u64) {
        if let Some(reading) = &mut self.reading {
            reading.offset = offset;
        }
    }
}
