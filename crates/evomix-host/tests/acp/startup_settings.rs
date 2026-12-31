//! Checks that a session which never started leaves no settings behind.

use std::path::{Path, PathBuf};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::mock_session::lock;

pub(crate) fn last_attempted(driver: &MockDriver) -> TestResult<PathBuf> {
    lock(&driver.attempted_settings)
        .last()
        .cloned()
        .ok_or_else(|| "no session start was attempted".into())
}

pub(crate) fn assert_removed(path: &Path, attempt: &str) {
    assert!(
        !path.exists(),
        "failed {attempt} must delete settings file: {path:?}"
    );
    assert!(
        !path.parent().is_some_and(Path::exists),
        "failed {attempt} must delete settings dir: {path:?}"
    );
}
