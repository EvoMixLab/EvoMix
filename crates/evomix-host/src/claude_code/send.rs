//! Sending a message: the paste, the send key pressed again until Claude Code accepts it, and
//! the hooks that must come once Claude Code works on it.

use std::time::Duration;

use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::claude_code::failure;
use crate::claude_code::ready;
use crate::claude_code::session::{ClaudeSession, ENDED};
use crate::claude_code::state::Shared;
use crate::claude_code::text::CleanedText;

/// How often the send key is pressed again while Claude Code has not accepted the message.
const KEY_REPEAT: Duration = Duration::from_millis(250);

impl ClaudeSession {
    /// Pastes the message and presses the key that sends it until Claude Code accepts it: the
    /// first key right after the paste, then one every 250 ms. Claude Code drops the key while it
    /// reads a picture in the message, and a key too many does nothing. A message Claude Code has
    /// not accepted by `deadline` ends Claude Code; one it works on without a hook reaching
    /// EvoMix within the hooks timeout ends it with `hooks_unreachable`.
    pub(super) async fn send_prompt(
        &self,
        text: &CleanedText,
        deadline: tokio::time::Instant,
    ) -> Result<(), DriverError> {
        let mut accepted = self.shared.acceptance();
        let seen = *accepted.borrow();
        match tokio::time::timeout_at(deadline, self.shared.writer.paste(text)).await {
            Ok(result) => result?,
            Err(_) => return Err(self.not_accepted().await),
        }
        let mut watch = HookWatch::new(&self.shared, self.hooks_timeout);
        loop {
            if *accepted.borrow() != seen {
                return Ok(());
            }
            let now = tokio::time::Instant::now();
            if watch.deadline().is_some_and(|hooks| now >= hooks) {
                return Err(self.hooks_unreachable().await);
            }
            if now >= deadline {
                return Err(self.not_accepted().await);
            }
            match tokio::time::timeout_at(deadline, self.shared.writer.send_key()).await {
                Ok(result) => result?,
                Err(_) => return Err(self.not_accepted().await),
            }
            self.wait_for_key(deadline, &mut accepted, &mut watch)
                .await?;
        }
    }

    /// Waits until the next key press is due, the message is accepted, or a hook arrives. A hook
    /// that arrives is noted, and the key keeps its cadence.
    async fn wait_for_key(
        &self,
        deadline: tokio::time::Instant,
        accepted: &mut watch::Receiver<u64>,
        watch: &mut HookWatch,
    ) -> Result<(), DriverError> {
        let next = (tokio::time::Instant::now() + KEY_REPEAT)
            .min(deadline)
            .min(watch.deadline().unwrap_or(deadline));
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(next) => return Ok(()),
                changed = accepted.changed() => {
                    if changed.is_err() {
                        return Err(DriverError::session_not_found(ENDED));
                    }
                    return Ok(());
                }
                result = watch.changed() => {
                    if result.is_err() {
                        return Err(DriverError::session_not_found(ENDED));
                    }
                }
            }
        }
    }

    /// Claude Code took the message and works on it, but no hook reaches EvoMix: the terminal
    /// reported `state=working` and no hook came within the wait. Claude Code is ended and the
    /// prompt fails with `hooks_unreachable`.
    async fn hooks_unreachable(&self) -> DriverError {
        let waited = ready::seconds(self.hooks_timeout);
        let detail = format!(
            "Claude Code took the message and started working on it, but its UserPromptSubmit hook did not reach EvoMix within {waited}, so EvoMix cannot see what Claude Code does. Add `http://127.0.0.1:*` to `allowedHttpHookUrls` in Claude Code's settings, then close the session and resume it. Do not send the message again: Claude Code had already taken it."
        );
        self.shared.agent_ended(detail.clone()).await;
        let _ = self.runtime.begin_teardown();
        failure("hooks_unreachable", detail)
    }

    /// The message was never accepted: Claude Code is ended and the session is closed, and the
    /// prompt fails with `message_not_accepted`.
    async fn not_accepted(&self) -> DriverError {
        let waited = ready::seconds(self.accept_timeout);
        let detail = format!(
            "Claude Code did not accept the message within {waited} and was ended. Resume the session and send the message again."
        );
        self.shared.agent_ended(detail.clone()).await;
        let _ = self.runtime.begin_teardown();
        failure("message_not_accepted", detail)
    }
}

/// Watches, while a message is sent, the terminal's `state=working` report and the hooks that
/// reach EvoMix. A `state=working` report starts the clock for the message's hook; any hook that
/// arrives stops it, because the hooks do reach EvoMix then.
struct HookWatch {
    working: watch::Receiver<u64>,
    hooks: watch::Receiver<u64>,
    timeout: Duration,
    deadline: Option<tokio::time::Instant>,
    arrived: bool,
}

impl HookWatch {
    /// Starts watching from now: reports and hooks before this moment count for nothing.
    fn new(shared: &Shared, timeout: Duration) -> Self {
        Self {
            working: shared.working_reports(),
            hooks: shared.hook_reports(),
            timeout,
            deadline: None,
            arrived: false,
        }
    }

    /// When the hooks of the message must have come, if their clock runs.
    fn deadline(&self) -> Option<tokio::time::Instant> {
        self.deadline
    }

    /// Waits for the next `state=working` report or hook; `Err` when the session is gone.
    async fn changed(&mut self) -> Result<(), ()> {
        tokio::select! {
            result = self.working.changed() => {
                if result.is_err() {
                    return Err(());
                }
                self.working.borrow_and_update();
                if !self.arrived {
                    self.deadline
                        .get_or_insert(tokio::time::Instant::now() + self.timeout);
                }
            }
            result = self.hooks.changed() => {
                if result.is_err() {
                    return Err(());
                }
                self.hooks.borrow_and_update();
                self.arrived = true;
                self.deadline = None;
            }
        }
        Ok(())
    }
}
