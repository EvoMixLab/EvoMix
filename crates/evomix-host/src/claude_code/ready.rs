//! Waiting until Claude Code can take a message: its start hook arrived and its terminal left line mode.

use std::time::Duration;

use tokio::time::{Instant, sleep, sleep_until};

use crate::acp::HookEventStream;
use crate::acp::driver::DriverError;
use crate::acp::hook_types::HookEvent;
use crate::claude_code::failure;
use crate::process::{End, Process};
use crate::pty::Pty;

/// How often the terminal's mode is read while a start waits; this never runs while a session is idle.
const MODE_CHECK: Duration = Duration::from_millis(20);

/// What the start of a session came to.
pub(crate) enum Startup {
    /// The start hook arrived and the terminal left line mode.
    Ready {
        /// Where Claude Code writes the session's transcript, as its start hook named it.
        transcript_path: Option<String>,
    },
    /// The process ended before it was ready.
    Exited,
    /// The process still runs, but it did not start or its terminal stayed in line mode.
    NotReady { session_started: bool },
}

/// What waiting for the terminal to leave line mode came to.
enum RawMode {
    Ready,
    Exited,
    TimedOut,
}

/// Waits until `hooks` delivers this session's start and the terminal left line mode, or until `timeout`.
pub(crate) async fn wait(
    process: &mut Process,
    pty: &Pty,
    hooks: &mut HookEventStream,
    session_id: &str,
    timeout: Duration,
) -> Startup {
    let deadline = Instant::now() + timeout;
    let started = tokio::select! {
        () = process.ended() => return Startup::Exited,
        started = session_start(hooks, session_id, deadline) => started,
    };
    let Some(transcript_path) = started else {
        return Startup::NotReady {
            session_started: false,
        };
    };
    match wait_raw_mode(process, pty, deadline).await {
        RawMode::Ready => Startup::Ready { transcript_path },
        RawMode::Exited => Startup::Exited,
        RawMode::TimedOut => Startup::NotReady {
            session_started: true,
        },
    }
}

/// This session's SessionStart and where its transcript is, or `None` when the deadline passed.
async fn session_start(
    hooks: &mut HookEventStream,
    session_id: &str,
    deadline: Instant,
) -> Option<Option<String>> {
    loop {
        let event = tokio::select! {
            () = sleep_until(deadline) => return None,
            event = hooks.recv() => event?,
        };
        if let Some(transcript_path) = our_start(&event, session_id) {
            return Some(transcript_path);
        }
    }
}

/// The transcript path of this session's SessionStart, or `None` for another event or another session.
fn our_start(event: &HookEvent, session_id: &str) -> Option<Option<String>> {
    let HookEvent::SessionStart(start) = event else {
        return None;
    };
    if start.session_id != session_id
        || !matches!(start.source.as_deref(), Some("startup" | "resume"))
    {
        return None;
    }
    Some(start.transcript_path.clone())
}

/// Waits until the terminal is out of line mode, where a long message would be lost without an error.
async fn wait_raw_mode(process: &mut Process, pty: &Pty, deadline: Instant) -> RawMode {
    loop {
        if matches!(pty.in_line_mode(), Ok(false)) {
            return RawMode::Ready;
        }
        tokio::select! {
            () = process.ended() => return RawMode::Exited,
            () = sleep_until(deadline) => return RawMode::TimedOut,
            () = sleep(MODE_CHECK) => {}
        }
    }
}

/// The error for a start whose process ended before it was ready.
pub(crate) fn exited(end: &End, output: &str) -> DriverError {
    let status = end.status;
    let output = output.trim();
    let message = if output.is_empty() {
        format!(
            "Claude Code ended before it was ready ({status}). Run `claude` once in this folder to see what it says, then try again."
        )
    } else {
        format!("Claude Code ended before it was ready ({status}): {output}")
    };
    failure("startup_exited", message)
}

/// The error for a start whose process kept running without becoming ready.
pub(crate) fn not_ready(session_started: bool, timeout: Duration) -> DriverError {
    let waited = seconds(timeout);
    let message = if session_started {
        format!(
            "Claude Code started but its terminal stayed in line mode for {waited}, so it cannot take a message. Try again."
        )
    } else {
        format!(
            "Claude Code did not report that it started within {waited}. Run `claude` once in this folder and answer its prompts (directory trust, sign-in), then try again."
        )
    };
    failure("startup_not_ready", message)
}

fn seconds(timeout: Duration) -> String {
    let secs = timeout.as_secs_f64();
    if secs.fract() == 0.0 {
        format!("{} seconds", timeout.as_secs())
    } else {
        format!("{secs} seconds")
    }
}
