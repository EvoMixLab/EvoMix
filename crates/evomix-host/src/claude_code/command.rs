//! The command line that starts Claude Code for a session.

use semver::Version;
use tokio::process::Command;

use crate::acp::driver::{DriverError, SessionSpec};
use crate::claude_code::failure;
use crate::{Environment, Program, ProgramError};

/// The oldest Claude Code version whose hooks and terminal behavior the driver relies on.
pub(crate) const LOWEST_VERSION: Version = Version::new(2, 1, 335);

/// Where to get Claude Code, for the error when it is missing.
const INSTALL_DOCS: &str = "https://code.claude.com/docs/en/setup";

/// Finds `claude` in the person's PATH and checks that it is new enough.
pub(crate) async fn find(environment: &Environment) -> Result<Program, DriverError> {
    match Program::find_named("claude", LOWEST_VERSION, environment.clone()).await {
        Ok(program) => Ok(program),
        Err(ProgramError::Missing { .. }) => Err(failure(
            "claude_not_found",
            format!(
                "Claude Code is not installed: `claude` is not in your PATH. Install it from {INSTALL_DOCS} and try again."
            ),
        )),
        Err(ProgramError::TooOld {
            path,
            found,
            lowest,
        }) => Err(failure(
            "claude_version",
            format!(
                "Claude Code at {} is version {found}, and EvoMix needs {lowest} or later. Update Claude Code and try again.",
                path.display()
            ),
        )),
        Err(ProgramError::NoVersion { path, reason }) => Err(failure(
            "claude_version",
            format!(
                "Claude Code at {} did not print a version: {reason}",
                path.display()
            ),
        )),
    }
}

/// The command that starts a new conversation under the session's id.
pub(crate) fn new_session(program: &Program, spec: &SessionSpec) -> Command {
    let mut command = program.command();
    command.current_dir(&spec.cwd);
    let session_id: &str = &spec.session_id.0;
    command.arg("--session-id").arg(session_id);
    command.arg("--settings").arg(&spec.settings_path);
    if let Some(model) = &spec.model {
        command.arg("--model").arg(model);
    }
    if let Some(mode) = &spec.permission_mode {
        command.arg("--permission-mode").arg(mode);
    }
    command
}
