//! Sending a message: the paste, the send key pressed again until Claude Code accepts it, and
//! the hooks that must come once Claude Code works on it.

use std::time::Duration;

use tokio::sync::watch;

use crate::acp::driver::DriverError;
use crate::claude_code::ready;
use crate::claude_code::session::{ClaudeSession, ENDED};
use crate::claude_code::state::Shared;
use crate::claude_code::text::CleanedText;

/// How often the send key is pressed again while Claude Code has not accepted the message.
const KEY_REPEAT: Duration = Duration::from_millis(250);

/// Why a message did not go out or was not confirmed.
pub(super) enum SendFailure {
    /// Claude Code must be ended: the prompt fails with `kind`, a `detail` of what happened and
    /// `advice` on what to do.
    End {
        kind: &'static str,
        detail: String,
        advice: String,
    },
    /// The terminal could not be written, such as one whose Claude Code is gone.
    Write(DriverError),
}

impl From<DriverError> for SendFailure {
    fn from(error: DriverError) -> Self {
        Self::Write(error)
    }
}

impl ClaudeSession {
    /// Pastes the message and presses the key that sends it until Claude Code accepts it: the
    /// first key right after the paste, then one every 250 ms. Claude Code drops the key while it
    /// reads a picture in the message, and a key too many does nothing. A message Claude Code has
    /// not accepted by `deadline` ends Claude Code; one in the transcript that no HTTP hook
    /// reached within the hooks timeout ends it with `hooks_unreachable`.
    pub(super) async fn send_prompt(
        &self,
        text: &CleanedText,
        deadline: tokio::time::Instant,
    ) -> Result<(), SendFailure> {
        let mut accepted = self.shared.acceptance();
        let seen = *accepted.borrow();
        match tokio::time::timeout_at(deadline, self.shared.writer.paste(text)).await {
            Ok(result) => result?,
            Err(_) => return Err(self.not_accepted()),
        }
        let mut watch = HookWatch::new(&self.shared, self.hooks_timeout);
        loop {
            if *accepted.borrow() != seen || watch.confirmed() {
                return Ok(());
            }
            let now = tokio::time::Instant::now();
            if watch.clock_expired(now) {
                self.shared.catch_up().await;
                watch.refresh(&self.shared);
                if watch.confirmed() {
                    return Ok(());
                }
                if watch.taken() {
                    return Err(self.hooks_unreachable(self.hooks_timeout));
                }
                // The report was not this message's: it is still in the box or still being read.
                watch.stop_clock();
            }
            if now >= deadline {
                return self.at_deadline(&mut watch).await;
            }
            match tokio::time::timeout_at(deadline, self.shared.writer.send_key()).await {
                Ok(result) => result?,
                Err(_) => return self.at_deadline(&mut watch).await,
            }
            self.wait_for_key(deadline, &mut accepted, &mut watch)
                .await?;
        }
    }

    /// The decision at the accept deadline, after the transcript caught up: the message is
    /// confirmed after all, or it fails with the hooks unreachable, unconfirmed, or not accepted.
    async fn at_deadline(&self, watch: &mut HookWatch) -> Result<(), SendFailure> {
        self.shared.catch_up().await;
        watch.refresh(&self.shared);
        if watch.confirmed() {
            return Ok(());
        }
        if watch.taken() {
            return Err(self.hooks_unreachable(self.accept_timeout));
        }
        if self.shared.turn_unreadable().await > 0 {
            return Err(self.not_confirmed());
        }
        Err(self.not_accepted())
    }

    /// Waits until the next key press is due, the message is accepted, or EvoMix learns more
    /// about it. The key keeps its cadence.
    async fn wait_for_key(
        &self,
        deadline: tokio::time::Instant,
        accepted: &mut watch::Receiver<u64>,
        watch: &mut HookWatch,
    ) -> Result<(), DriverError> {
        let next = (tokio::time::Instant::now() + KEY_REPEAT)
            .min(deadline)
            .min(watch.clock().unwrap_or(deadline));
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
                    if watch.confirmed() {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Claude Code took the message and works on it, but no HTTP hook reaches EvoMix: the
    /// transcript has the message and no HTTP hook came within `waited`. Claude Code must be
    /// ended, and the prompt fails with `hooks_unreachable`.
    fn hooks_unreachable(&self, waited: Duration) -> SendFailure {
        let waited = ready::seconds(waited);
        let detail = format!(
            "Claude Code took the message and started working on it, but no HTTP hook of this session reached EvoMix within {waited}, so EvoMix cannot see what Claude Code does."
        );
        SendFailure::End {
            kind: "hooks_unreachable",
            detail,
            advice: "Add `http://127.0.0.1:*` to `allowedHttpHookUrls` in Claude Code's settings, then close the session and resume it. Do not send the message again: Claude Code had already taken it.".to_owned(),
        }
    }

    /// The message was never accepted: Claude Code must be ended, and the prompt fails with
    /// `message_not_accepted`.
    fn not_accepted(&self) -> SendFailure {
        let waited = ready::seconds(self.accept_timeout);
        SendFailure::End {
            kind: "message_not_accepted",
            detail: format!(
                "Claude Code did not accept the message within {waited} and was ended."
            ),
            advice: "Close the session, resume it and send the message again.".to_owned(),
        }
    }

    /// The message was not confirmed: a line of the transcript could not be read, so it may hold
    /// the message's `user` row. Claude Code must be ended, and the person has to look at the
    /// conversation instead of sending the message again.
    fn not_confirmed(&self) -> SendFailure {
        let waited = ready::seconds(self.accept_timeout);
        SendFailure::End {
            kind: "message_not_accepted",
            detail: format!(
                "EvoMix did not see Claude Code accept the message within {waited}, and a line of its transcript could not be read, so EvoMix cannot tell whether Claude Code took the message. Claude Code is ended."
            ),
            advice:
                "Close the session and resume it to see whether the message is in the conversation."
                    .to_owned(),
        }
    }
}

/// Watches, while a message is sent, the terminal's `state=working` report, the HTTP hooks and
/// the transcript. The message is confirmed when the transcript holds its `user` row and an HTTP
/// hook reached EvoMix. The hooks clock runs from `state=working` or from that row until an HTTP
/// hook arrives, and only a message the transcript holds can be taken as Claude Code's.
struct HookWatch {
    working: watch::Receiver<u64>,
    hooks: watch::Receiver<u64>,
    rows: watch::Receiver<u64>,
    timeout: Duration,
    clock: Option<tokio::time::Instant>,
    http_hook: bool,
    taken: bool,
}

impl HookWatch {
    /// Starts watching from now: reports, hooks and rows before this moment count for nothing.
    fn new(shared: &Shared, timeout: Duration) -> Self {
        Self {
            working: shared.working_reports(),
            hooks: shared.http_hook_reports(),
            rows: shared.taken_reports(),
            timeout,
            clock: None,
            http_hook: false,
            taken: shared.prompt_taken(),
        }
    }

    /// When the hooks clock runs out, if it runs.
    fn clock(&self) -> Option<tokio::time::Instant> {
        self.clock
    }

    fn clock_expired(&self, now: tokio::time::Instant) -> bool {
        self.clock.is_some_and(|at| now >= at)
    }

    fn stop_clock(&mut self) {
        self.clock = None;
    }

    /// Takes the transcript as it stands now, after the tailer caught up.
    fn refresh(&mut self, shared: &Shared) {
        if shared.prompt_taken() {
            self.taken = true;
        }
    }

    /// Whether the transcript holds the message and HTTP hooks reach EvoMix.
    fn confirmed(&self) -> bool {
        self.taken && self.http_hook
    }

    /// Whether the transcript holds the message.
    fn taken(&self) -> bool {
        self.taken
    }

    fn start_clock(&mut self, now: tokio::time::Instant) {
        if !self.http_hook && self.clock.is_none() {
            self.clock = Some(now + self.timeout);
        }
    }

    /// Waits for the next `state=working` report, HTTP hook or transcript row; `Err` when the
    /// session is gone.
    async fn changed(&mut self) -> Result<(), ()> {
        tokio::select! {
            result = self.working.changed() => {
                if result.is_err() {
                    return Err(());
                }
                self.working.borrow_and_update();
                self.start_clock(tokio::time::Instant::now());
            }
            result = self.hooks.changed() => {
                if result.is_err() {
                    return Err(());
                }
                self.hooks.borrow_and_update();
                self.http_hook = true;
                self.clock = None;
            }
            result = self.rows.changed() => {
                if result.is_err() {
                    return Err(());
                }
                self.rows.borrow_and_update();
                self.taken = true;
                self.start_clock(tokio::time::Instant::now());
            }
        }
        Ok(())
    }
}
