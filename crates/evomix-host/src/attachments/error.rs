use std::{fmt, io};

use crate::StoreError;

/// Why something cannot be added to a message. It never says its name or where it is, so it can go
/// into a log.
#[derive(Debug)]
pub enum AttachError {
    /// There is nothing at this path.
    Missing,
    /// It cannot be opened or read.
    Access(io::Error),
    /// Its disk has not answered within 30 seconds.
    Slow,
    /// It is neither a file nor a folder, or it is the whole disk.
    Kind,
    /// Its path would not reach an agent as it is.
    Name,
    /// A picture with too many bytes or pixels.
    LargePicture,
    /// Too much data without a file of its own.
    LargeData,
    /// A picture that cannot be read.
    Damaged,
    /// The copy cannot be written.
    Copy(io::Error),
    /// The record cannot be written.
    Store(StoreError),
}

impl fmt::Display for AttachError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Missing => "it is not there",
            Self::Access(reason) => return write!(formatter, "it cannot be opened: {reason}"),
            Self::Slow => "its disk does not answer",
            Self::Kind => "it is neither a file nor a folder that can be attached",
            Self::Name => "its path has characters that cannot be passed on",
            Self::LargePicture => "the picture is too large",
            Self::LargeData => "the data is too large",
            Self::Damaged => "the picture is damaged",
            Self::Copy(reason) => return write!(formatter, "cannot write a copy: {reason}"),
            Self::Store(failure) => return failure.fmt(formatter),
        };
        formatter.write_str(text)
    }
}

impl std::error::Error for AttachError {}
