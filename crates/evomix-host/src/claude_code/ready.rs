//! Waiting until Claude Code can take a message: its start hook arrived and it reported `state=idle`.

use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::acp::HookEventStream;
use crate::acp::driver::DriverError;
use crate::acp::hook_types::HookEvent;
use crate::claude_code::failure;
use crate::process::{End, Process};

/// What the start of a session came to.
pub(crate) enum Startup {
    /// The start hook arrived and the terminal reported `state=idle`.
    Ready {
        /// Where Claude Code writes the session's transcript, as its start hook named it.
        transcript_path: Option<String>,
    },
    /// The process ended before it was ready.
    Exited,
    /// The process still runs, but it did not start or never reported that it can take a message.
    NotReady { session_started: bool },
}

/// Waits until `hooks` delivers this session's start and `idle` turns true, in either order, or
/// until `timeout`.
pub(crate) async fn wait(
    process: &mut Process,
    hooks: &mut HookEventStream,
    idle: &mut watch::Receiver<bool>,
    session_id: &str,
    timeout: Duration,
) -> Startup {
    let deadline = Instant::now() + timeout;
    let mut started: Option<Option<String>> = None;
    let mut idle_seen = false;
    let mut idle_gone = false;
    loop {
        if let (Some(transcript_path), true) = (&started, idle_seen) {
            return Startup::Ready {
                transcript_path: transcript_path.clone(),
            };
        }
        tokio::select! {
            () = process.ended() => return Startup::Exited,
            () = sleep_until(deadline) => {
                return Startup::NotReady { session_started: started.is_some() };
            }
            event = hooks.recv(), if started.is_none() => match event {
                Some(event) => {
                    if let Some(transcript_path) = our_start(&event, session_id) {
                        started = Some(transcript_path);
                    }
                }
                None => return Startup::NotReady { session_started: false },
            },
            changed = idle.changed(), if !idle_seen && !idle_gone => match changed {
                Ok(()) => idle_seen = *idle.borrow(),
                Err(_) => idle_gone = true,
            },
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
            "Claude Code started but did not report that it can take a message within {waited}. A screen may be waiting for an answer; run `claude` once in this folder and answer its prompts, then try again."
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
