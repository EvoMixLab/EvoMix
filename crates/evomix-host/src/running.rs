//! What runs an agent, as the conversation sees it: a program with its watcher, or a server in this
//! process.

use std::fs::File;
use std::future::pending;
use std::io;

use crate::output::last_errors;
use crate::process::{End, Process};
use crate::server::Server;

/// How a run of an agent is over.
pub struct Over {
    /// Whether the agent ended without a failure, and not by itself. A stop that ends so is `Stopped`.
    pub clean: bool,
    /// Whether something that the agent has started may still be running. After a failure, nobody knows.
    pub may_be_left: bool,
    /// For people to read.
    pub status: String,
    /// What a program wrote to its error output last.
    pub errors: String,
}

impl Over {
    /// Reads the errors of a program that is over, which the watcher has removed.
    pub async fn of_program(end: io::Result<End>, errors: File) -> Self {
        let errors = last_errors(errors)
            .await
            .unwrap_or_else(|error| error.to_string());
        match end {
            Ok(end) => Self {
                clean: !end.by_itself,
                may_be_left: false,
                status: end.status.to_string(),
                errors,
            },
            Err(error) => Self {
                clean: false,
                may_be_left: true,
                status: error.to_string(),
                errors,
            },
        }
    }
}

/// What runs an agent: a program with its watcher, or a server in this process.
pub enum Running {
    Program { process: Box<Process>, errors: File },
    Server(Server),
}

impl Running {
    /// A server is over when its output ends, which the conversation reads, so this never returns for
    /// one.
    pub async fn ended(&mut self) {
        match self {
            Self::Program { process, .. } => process.ended().await,
            Self::Server(_) => pending().await,
        }
    }
}
