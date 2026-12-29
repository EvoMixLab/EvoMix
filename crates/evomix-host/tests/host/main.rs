mod abandoned;
mod app;
mod cleanup;
mod environment;
mod kill;
mod program;
#[cfg(target_os = "macos")]
mod sandbox;
mod scripted;
mod session;
mod startup;
mod storage;
mod support;
mod terminal;
mod watcher;

use std::path::PathBuf;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The folder with the scripts that stand in for shells and agents.
fn programs() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "host", "programs"]
        .iter()
        .collect()
}
