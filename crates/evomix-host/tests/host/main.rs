mod app;
mod claude;
mod cleanup;
mod environment;
mod program;
mod real_claude;
mod recordings;
mod scripted;
mod session;

use std::path::PathBuf;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The folder with the scripts that stand in for shells and agents.
fn programs() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "host", "programs"]
        .iter()
        .collect()
}
