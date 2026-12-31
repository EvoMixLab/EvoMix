//! Waiting until Claude Code can take a message: its start hook arrived and it reported `state=idle`.

use std::os::unix::fs::MetadataExt;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::acp::HookEventStream;
use crate::acp::driver::DriverError;
use crate::acp::hook_types::HookEvent;
use crate::claude_code::status::Signs;
use crate::claude_code::{failure, failure_advice};
use crate::process::{End, Process};

/// What the start of a session came to.
pub(crate) enum Startup {
    /// The start hook arrived and the terminal reported `state=idle`.
    Ready {
        /// Where Claude Code writes the session's transcript, as its start hook named it.
        transcript_path: Option<String>,
        /// How long the transcript file was when the start hook arrived, before Claude Code
        /// was ready: what a resumed conversation holds at spawn, which its tailer skips.
        transcript_len: Option<u64>,
        /// The file that held those bytes when the start hook arrived.
        transcript_ino: Option<u64>,
    },
    /// The process ended before it was ready.
    Exited,
    /// The process still runs, but it did not start or never reported that it can take a message.
    /// `asked` says whether Claude Code asked the terminal whether it reports its state, and
    /// `idle` whether it reported `state=idle`.
    NotReady {
        session_started: bool,
        asked: bool,
        idle: bool,
    },
}

impl Startup {
    /// The start that did not become ready, with what the terminal reported so far.
    fn not_ready(session_started: bool, signs: &Signs) -> Self {
        Startup::NotReady {
            session_started,
            asked: signs.asked,
            idle: signs.idle,
        }
    }
}

/// Waits until `hooks` delivers this session's start and `signs` turns `idle`, in either order,
/// or until `timeout`.
pub(crate) async fn wait(
    process: &mut Process,
    hooks: &mut HookEventStream,
    signs: &mut watch::Receiver<Signs>,
    session_id: &str,
    timeout: Duration,
) -> Startup {
    let deadline = Instant::now() + timeout;
    let mut started: Option<Started> = None;
    let mut idle_seen = signs.borrow().idle;
    let mut idle_gone = false;
    loop {
        if let (Some(started), true) = (&started, idle_seen) {
            return Startup::Ready {
                transcript_path: started.transcript_path.clone(),
                transcript_len: started.transcript_len,
                transcript_ino: started.transcript_ino,
            };
        }
        tokio::select! {
            () = process.ended() => return Startup::Exited,
            () = sleep_until(deadline) => {
                return Startup::not_ready(started.is_some(), &signs.borrow());
            }
            event = hooks.recv(), if started.is_none() => match event {
                Some(event) => {
                    if let Some(transcript_path) = our_start(&event, session_id) {
                        let meta = match &transcript_path {
                            Some(path) => tokio::fs::metadata(path).await.ok(),
                            None => None,
                        };
                        started = Some(Started {
                            transcript_path,
                            transcript_len: meta.as_ref().map(std::fs::Metadata::len),
                            transcript_ino: meta.as_ref().map(std::fs::Metadata::ino),
                        });
                    }
                }
                None => return Startup::not_ready(false, &signs.borrow()),
            },
            changed = signs.changed(), if !idle_seen && !idle_gone => match changed {
                Ok(()) => idle_seen = signs.borrow().idle,
                Err(_) => idle_gone = true,
            },
        }
    }
}

/// What the start hook of this session said, with the length of the transcript when it came.
struct Started {
    transcript_path: Option<String>,
    transcript_len: Option<u64>,
    transcript_ino: Option<u64>,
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
    if output.is_empty() {
        return failure_advice(
            "startup_exited",
            format!("Claude Code ended before it was ready ({status})."),
            "Run `claude` once in this folder to see what it says, then try again.",
        );
    }
    failure(
        "startup_exited",
        format!("Claude Code ended before it was ready ({status}): {output}"),
    )
}

/// The error for a start whose process kept running without becoming ready.
pub(crate) fn not_ready(
    session_started: bool,
    idle: bool,
    asked: bool,
    timeout: Duration,
) -> DriverError {
    let waited = seconds(timeout);
    if !session_started && idle {
        return failure_advice(
            "hooks_unreachable",
            format!(
                "Claude Code reported that it is idle, but no SessionStart hook for this session reached EvoMix within {waited}. The settings `disableAllHooks` in your Claude Code settings, or `allowManagedHooksOnly` from your organization, can keep Claude Code's hooks from EvoMix."
            ),
            "Turn off `disableAllHooks`, or ask your organization about `allowManagedHooksOnly`, and try again.",
        );
    }
    if !session_started {
        return failure_advice(
            "startup_not_ready",
            format!("Claude Code did not report that it started within {waited}."),
            "Run `claude` once in this folder and answer its prompts (directory trust, sign-in), then try again.",
        );
    }
    if asked {
        return failure_advice(
            "startup_not_ready",
            format!(
                "Claude Code started but did not report that it can take a message within {waited}. A screen may be waiting for an answer."
            ),
            "Run `claude` once in this folder and answer its prompts, then try again.",
        );
    }
    failure_advice(
        "startup_not_ready",
        format!(
            "Claude Code started but did not report that it can take a message within {waited}, and it never asked the terminal whether it reports its state. CLAUDE_CODE_DISABLE_TERMINAL_TITLE, in the environment or under `env` in a settings file, keeps Claude Code from reporting its state."
        ),
        "If it is set, unset it and try again. Otherwise run `claude` once in this folder and answer its prompts, then try again.",
    )
}

pub(crate) fn seconds(timeout: Duration) -> String {
    let secs = timeout.as_secs_f64();
    if secs.fract() == 0.0 {
        format!("{} seconds", timeout.as_secs())
    } else {
        format!("{secs} seconds")
    }
}
