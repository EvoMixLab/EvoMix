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
    /// A buffer whose file already holds `offset` bytes that were read before, on a line boundary
    /// and taken before `--resume` writes, such as the turns of a session that `--resume` appends
    /// to: only the bytes after them are given out.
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

    /// Where the last complete line ends: the offset minus the bytes of a line whose newline has
    /// not arrived yet.
    pub fn complete_offset(&self) -> u64 {
        self.offset - self.partial.len() as u64
    }

    /// Returns the lines the new bytes complete, without their newline; a growing line waits
    /// for the next call.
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
