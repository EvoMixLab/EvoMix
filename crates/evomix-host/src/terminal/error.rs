//! Why something did not reach a program.

use std::error::Error;
use std::fmt;

use super::screen::Crashed;

/// The program has ended, so nothing can be written any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended;

/// Why a program does not get what a person has done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    Ended,
    /// More than 1 MB would wait.
    Full,
}

/// Nobody can use a terminal whose screen cannot be read, so it is closed.
impl From<Crashed> for Ended {
    fn from(_: Crashed) -> Self {
        Self
    }
}

impl From<Ended> for InputError {
    fn from(_: Ended) -> Self {
        Self::Ended
    }
}

impl fmt::Display for Ended {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the program in the terminal has ended")
    }
}

impl fmt::Display for InputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ended => Ended.fmt(formatter),
            Self::Full => formatter.write_str("too much text waits for the program already"),
        }
    }
}

impl Error for Ended {}

impl Error for InputError {}
