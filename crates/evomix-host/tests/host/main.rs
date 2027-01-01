mod abandoned;
mod app;
mod cleanup;
mod delivery;
mod environment;
mod kill;
mod list;
mod pages;
mod program;
mod pty;
#[cfg(target_os = "macos")]
mod sandbox;
mod scripted;
mod session;
mod startup;
mod storage;
mod support;
mod terminal;
mod terminal_input;
mod terminal_views;
mod terminal_writing;
mod watcher;
mod window;

use std::path::PathBuf;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The folder with the scripts that stand in for shells and agents.
fn programs() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "host", "programs"]
        .iter()
        .collect()
}
