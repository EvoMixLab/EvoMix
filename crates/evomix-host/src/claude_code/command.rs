//! The command line that starts Claude Code for a session.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use semver::Version;
use tokio::process::Command;

use crate::acp::driver::{DriverError, SessionSpec};
use crate::claude_code::{failure, failure_advice};
use crate::{Environment, Program, ProgramError};

/// The oldest Claude Code version whose hooks and terminal behavior the driver relies on.
pub(crate) const LOWEST_VERSION: Version = Version::new(2, 1, 335);

/// The first version that saves a session started inside another one (`CLAUDE_CODE_CHILD_SESSION`).
pub(crate) const CHILD_SESSION_SAVED_FROM: Version = Version::new(2, 1, 337);

/// Where to get Claude Code, for the error when it is missing.
const INSTALL_DOCS: &str = "https://code.claude.com/docs/en/setup";

/// Finds `claude` in the person's PATH and checks that it is new enough.
pub(crate) async fn find(environment: &Environment) -> Result<Program, DriverError> {
    match Program::find_named("claude", LOWEST_VERSION, environment.clone()).await {
        Ok(program) => Ok(program),
        Err(ProgramError::Missing { .. }) => Err(failure_advice(
            "claude_not_found",
            "Claude Code is not installed: `claude` is not in your PATH.".to_owned(),
            &format!("Install it from {INSTALL_DOCS} and try again."),
        )),
        Err(ProgramError::TooOld {
            path,
            found,
            lowest,
        }) => Err(failure_advice(
            "claude_version",
            format!(
                "Claude Code at {} is version {found}, and EvoMix needs {lowest} or later.",
                path.display()
            ),
            "Update Claude Code and try again.",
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

/// Refuses a program the caller found when its version is below what the driver needs.
pub(crate) fn check_version(program: &Program) -> Result<(), DriverError> {
    if program.version < LOWEST_VERSION {
        return Err(failure_advice(
            "claude_version",
            format!(
                "Claude Code at {} is version {}, and EvoMix needs {LOWEST_VERSION} or later.",
                program.path.display(),
                program.version
            ),
            "Update Claude Code and try again.",
        ));
    }
    Ok(())
}

/// The command that starts a new conversation under the session's id.
pub(crate) fn new_session(
    program: &Program,
    spec: &SessionSpec,
    mcp_config: Option<&Path>,
) -> Command {
    let mut command = program.command();
    command.current_dir(&spec.cwd);
    let session_id: &str = &spec.session_id.0;
    command.arg("--session-id").arg(session_id);
    add_shared(&mut command, spec, mcp_config);
    terminal_environment(&mut command);
    command
}

/// The command that continues the conversation `spec.session_id` names, which Claude Code
/// appends to its own record; a conversation it does not have ends with an error.
pub(crate) fn resume(program: &Program, spec: &SessionSpec, mcp_config: Option<&Path>) -> Command {
    let mut command = program.command();
    command.current_dir(&spec.cwd);
    let session_id: &str = &spec.session_id.0;
    command.arg("--resume").arg(session_id);
    add_shared(&mut command, spec, mcp_config);
    terminal_environment(&mut command);
    command
}

/// What every start of a session passes: its settings file, its MCP servers, and the choices.
fn add_shared(command: &mut Command, spec: &SessionSpec, mcp_config: Option<&Path>) {
    command.arg("--settings").arg(&spec.settings_path);
    if let Some(path) = mcp_config {
        command.arg("--mcp-config").arg(path);
    }
    add_choices(command, spec);
}

/// The model and permission mode, each only when the person chose one.
fn add_choices(command: &mut Command, spec: &SessionSpec) {
    if let Some(model) = &spec.model {
        command.arg("--model").arg(model);
    }
    if let Some(mode) = &spec.permission_mode {
        command.arg("--permission-mode").arg(mode);
    }
}

/// Gives the program the terminal it runs on: `TERM` and `COLORTERM`, and none of what another
/// terminal left behind. Everything else stays as the person's profile set it.
pub(crate) fn terminal_environment(command: &mut Command) {
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    let leftover: Vec<OsString> = command
        .as_std()
        .get_envs()
        .map(|(name, _)| name.to_os_string())
        .filter(|name| is_leftover_terminal(name))
        .collect();
    for name in leftover {
        command.env_remove(name);
    }
}

/// Variables that describe another terminal, which EvoMix is not.
fn is_leftover_terminal(name: &OsStr) -> bool {
    const NAMES: [&str; 20] = [
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
        "TERM_SESSION_ID",
        "TERMINFO",
        "TERMCAP",
        "COLORFGBG",
        "LINES",
        "COLUMNS",
        "WINDOWID",
        "GPG_TTY",
        "VTE_VERSION",
        "TMUX",
        "TMUX_PANE",
        "STY",
        "WINDOW",
        "LC_TERMINAL",
        "LC_TERMINAL_VERSION",
        "TILIX_ID",
        "WT_SESSION",
        "WT_PROFILE_ID",
    ];
    const PREFIXES: [&str; 8] = [
        "ITERM_",
        "KITTY_",
        "WEZTERM_",
        "GHOSTTY_",
        "ALACRITTY_",
        "KONSOLE_",
        "GNOME_TERMINAL_",
        "ZELLIJ",
    ];
    let Some(name) = name.to_str() else {
        return false;
    };
    NAMES.contains(&name) || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// Refuses to start when the person's environment holds a variable that takes away what EvoMix
/// needs from Claude Code, whatever its version.
pub(crate) fn refuse_environment(environment: &Environment) -> Result<(), DriverError> {
    if is_set(environment, "CLAUDE_CODE_SKIP_PROMPT_HISTORY") {
        return Err(failure_advice(
            "claude_environment",
            "CLAUDE_CODE_SKIP_PROMPT_HISTORY is set, so Claude Code would keep no transcript. EvoMix needs the transcript to show and continue the session.".to_owned(),
            "Unset it and try again.",
        ));
    }
    if is_set(environment, "CLAUDE_CODE_DISABLE_TERMINAL_TITLE") {
        return Err(failure_advice(
            "claude_environment",
            "CLAUDE_CODE_DISABLE_TERMINAL_TITLE is set, so Claude Code would not report its state and EvoMix could not tell when it is ready.".to_owned(),
            "Unset it and try again.",
        ));
    }
    Ok(())
}

/// Refuses to start when a variable keeps Claude Code from saving the transcript before 2.1.337.
pub(crate) fn refuse_child_session(
    environment: &Environment,
    program: &Program,
) -> Result<(), DriverError> {
    if program.version < CHILD_SESSION_SAVED_FROM
        && is_set(environment, "CLAUDE_CODE_CHILD_SESSION")
    {
        return Err(failure_advice(
            "claude_environment",
            format!(
                "CLAUDE_CODE_CHILD_SESSION is set, and Claude Code {} does not save a session that was started inside another one, so EvoMix would have no transcript.",
                program.version
            ),
            &format!(
                "Unset it, or update Claude Code to {CHILD_SESSION_SAVED_FROM} or later, and try again."
            ),
        ));
    }
    Ok(())
}

fn is_set(environment: &Environment, name: &str) -> bool {
    environment.get(name).is_some_and(|value| !value.is_empty())
}
