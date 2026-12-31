//! Stopping a running turn: the keys that stop Claude Code, the draft clear after the stop, and the
//! fallback that ends Claude Code when no stop comes.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::{oneshot, watch};

use crate::acp::driver::DriverError;
use crate::claude_code::runtime::Runtime;
use crate::claude_code::state::Shared;
use crate::claude_code::turn_end::CancelPhase;
use crate::claude_code::writer::Write;

/// How long a cancelled turn has to stop before Claude Code is ended.
pub(crate) const FALLBACK: Duration = Duration::from_secs(3);

/// Esc goes out this long after Ctrl+C, when no stop has come.
const ESC_AFTER: Duration = Duration::from_millis(500);
/// Ctrl+C goes out again this long after the first key, when no stop has come.
const SECOND_CTRL_C_AFTER: Duration = Duration::from_secs(2);
/// Two Ctrl+C this close stop Claude Code when nothing runs, unless an Interrupt came between them.
const CTRL_C_GAP: Duration = Duration::from_millis(1500);

const CTRL_C: &[u8] = b"\x03";
const ESC: &[u8] = b"\x1b";
const CTRL_U: &[u8] = b"\x15";
const CTRL_K: &[u8] = b"\x0b";

const CLEAR_DELAY: Duration = Duration::from_millis(150);
const CLEAR_STEP: Duration = Duration::from_millis(50);
const CLEAR_PRESSES: usize = 12;
const CLEAR_SETTLE: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Key {
    CtrlC,
    Esc,
}

impl Key {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::CtrlC => CTRL_C,
            Self::Esc => ESC,
        }
    }
}

/// When Ctrl+C last went out, and how many Interrupt hooks had come by then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    at: Instant,
    interrupts: u64,
}

/// Stops the running turn of one session.
pub(crate) struct Canceller {
    shared: Arc<Shared>,
    runtime: Arc<Runtime>,
    fallback: Duration,
    last_ctrl_c: Mutex<Option<Press>>,
}

impl Canceller {
    pub(crate) fn new(shared: Arc<Shared>, runtime: Arc<Runtime>, fallback: Duration) -> Self {
        Self {
            shared,
            runtime,
            fallback,
            last_ctrl_c: Mutex::new(None),
        }
    }

    /// Presses keys until the turn stops, then queues the draft clear behind the stop. The
    /// fallback time counts from the cancel, also while Claude Code has not accepted the message.
    pub(crate) async fn cancel(&self) -> Result<(), DriverError> {
        let deadline = Instant::now() + self.fallback;
        let mut changed = self.shared.answers_watch();
        match settled_phase(&self.shared, &self.runtime, &mut changed, deadline).await {
            CancelPhase::Live => {}
            // A stop that came before the cancel may still have put the message back into the box.
            CancelPhase::Over => return self.stopped().await,
            CancelPhase::Idle => return Ok(()),
            // Claude Code did not accept the message in time: step 4 of the cancel steps ends it.
            CancelPhase::Pending => {
                self.fall_back("did not accept the message").await;
                return Ok(());
            }
        }
        if self
            .stop_keys(&mut changed, Instant::now(), deadline)
            .await?
        {
            self.stopped().await
        } else {
            self.fall_back("did not stop").await;
            Ok(())
        }
    }

    /// Presses the stop keys of a live turn: Ctrl+C, Esc half a second later, and Ctrl+C again two
    /// seconds after the first. No key goes out at or after `deadline`, the time step 4 gives the
    /// turn to stop. Returns whether the turn stopped.
    async fn stop_keys(
        &self,
        changed: &mut watch::Receiver<u64>,
        live_at: Instant,
        deadline: Instant,
    ) -> Result<bool, DriverError> {
        let esc_at = live_at + ESC_AFTER;
        if self.ctrl_c_may_start(live_at) {
            self.press(Key::CtrlC).await?;
            if !self.live_until(changed, esc_at.min(deadline)).await {
                return Ok(true);
            }
            if esc_at >= deadline {
                return Ok(false);
            }
            self.press(Key::Esc).await?;
        } else {
            self.press(Key::Esc).await?;
        }
        // Two seconds after the first key, so this Ctrl+C is never within 1.5 s of an earlier one.
        let again_at = live_at + SECOND_CTRL_C_AFTER;
        if !self.live_until(changed, again_at.min(deadline)).await {
            return Ok(true);
        }
        if again_at >= deadline {
            return Ok(false);
        }
        self.press(Key::CtrlC).await?;
        Ok(!self.live_until(changed, deadline).await)
    }

    /// Writes one key, as a write of its own.
    async fn press(&self, key: Key) -> Result<(), DriverError> {
        if key == Key::CtrlC {
            let press = Press {
                at: Instant::now(),
                interrupts: self.shared.interrupts(),
            };
            *lock(&self.last_ctrl_c) = Some(press);
        }
        self.shared
            .writer
            .run(vec![Write::Bytes(key.bytes().to_vec())])
            .await
    }

    fn ctrl_c_may_start(&self, now: Instant) -> bool {
        ctrl_c_allowed(*lock(&self.last_ctrl_c), now, self.shared.interrupts())
    }

    /// Waits until `deadline`. False when the turn stopped first, so no key goes out after its stop.
    async fn live_until(&self, changed: &mut watch::Receiver<u64>, deadline: Instant) -> bool {
        loop {
            if self.shared.cancel_phase().await != CancelPhase::Live {
                return false;
            }
            if Instant::now() >= deadline {
                return true;
            }
            tokio::select! {
                () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {}
                result = changed.changed() => {
                    if result.is_err() {
                        return false;
                    }
                }
            }
        }
    }

    /// The turn stopped: the draft that Claude Code may have put back is cleared before the next
    /// message goes out. A turn that ended another way has no draft to clear.
    async fn stopped(&self) -> Result<(), DriverError> {
        if self.shared.cancel_phase().await != CancelPhase::Over {
            return Ok(());
        }
        let cleared = self.shared.writer.queue(clear_steps()).await?;
        tokio::spawn(report_clear(cleared, self.shared.clone()));
        Ok(())
    }

    /// The turn did not stop in time: the end is told here, because a stop asked for aborts the
    /// hook consumer before it can pass the end on, and the supervisor then ends Claude Code.
    /// The prompt still answers `cancelled`. `what` says what Claude Code did not do in time.
    async fn fall_back(&self, what: &str) {
        let detail = format!(
            "Claude Code {what} within {:.1} seconds of a cancel, so EvoMix ended it",
            self.fallback.as_secs_f64()
        );
        tracing::warn!(%detail, "a cancel ended Claude Code");
        if !self.shared.is_ended() {
            self.shared.agent_ended(detail).await;
        }
        self.runtime.begin_teardown();
    }
}

/// Waits while the turn's message is not in the terminal yet, then says where the turn stands.
/// Returns `Pending` when `deadline` comes first.
async fn settled_phase(
    shared: &Shared,
    runtime: &Runtime,
    changed: &mut watch::Receiver<u64>,
    deadline: Instant,
) -> CancelPhase {
    let mut done = runtime.done();
    loop {
        let phase = shared.cancel_phase().await;
        if phase != CancelPhase::Pending {
            return phase;
        }
        if Instant::now() >= deadline {
            return CancelPhase::Pending;
        }
        tokio::select! {
            result = changed.changed() => {
                if result.is_err() {
                    return CancelPhase::Idle;
                }
            }
            _ = done.wait_for(|finished| *finished) => return CancelPhase::Idle,
            () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                return CancelPhase::Pending;
            }
        }
    }
}

/// Whether a cancel may start with Ctrl+C: not when the last Ctrl+C came less than 1.5 s ago and no
/// Interrupt came since.
fn ctrl_c_allowed(last: Option<Press>, now: Instant, interrupts: u64) -> bool {
    match last {
        None => true,
        Some(press) => {
            now.saturating_duration_since(press.at) >= CTRL_C_GAP || interrupts > press.interrupts
        }
    }
}

/// Ctrl+U twelve times 50 ms apart, then Ctrl+K, which also clears the letter under the cursor in
/// vim's normal mode. Ctrl+Y is never sent, because it pastes the draft back.
fn clear_steps() -> Vec<Write> {
    let mut steps = vec![Write::Wait(CLEAR_DELAY)];
    for _ in 0..CLEAR_PRESSES {
        steps.push(Write::Bytes(CTRL_U.to_vec()));
        steps.push(Write::Wait(CLEAR_STEP));
    }
    steps.push(Write::Bytes(CTRL_K.to_vec()));
    steps.push(Write::Wait(CLEAR_SETTLE));
    steps
}

/// Marks the session faulty when the terminal did not take the clear, so the next message is not
/// sent with the draft still in the box.
async fn report_clear(cleared: oneshot::Receiver<Result<(), DriverError>>, shared: Arc<Shared>) {
    if let Ok(Err(error)) = cleared.await {
        shared.set_fault("write_failed", error.message.clone(), error.message);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_c_waits_one_and_a_half_seconds_after_the_last_one_unless_an_interrupt_came() {
        let now = Instant::now();
        let recent = Some(Press {
            at: now - Duration::from_millis(900),
            interrupts: 3,
        });
        assert!(!ctrl_c_allowed(recent, now, 3));
        assert!(
            ctrl_c_allowed(recent, now, 4),
            "an Interrupt came in between"
        );
        let old = Some(Press {
            at: now - Duration::from_millis(1600),
            interrupts: 3,
        });
        assert!(ctrl_c_allowed(old, now, 3));
        assert!(ctrl_c_allowed(None, now, 0));
    }

    #[test]
    fn the_draft_clear_is_ctrl_u_twelve_times_then_ctrl_k_and_never_ctrl_y() {
        let steps = clear_steps();
        let keys: Vec<&[u8]> = steps
            .iter()
            .filter_map(|step| match step {
                Write::Bytes(bytes) => Some(bytes.as_slice()),
                Write::Wait(_) => None,
            })
            .collect();
        assert_eq!(keys.len(), 13, "{keys:?}");
        assert!(keys[..12].iter().all(|key| *key == CTRL_U));
        assert_eq!(keys[12], CTRL_K);
        assert!(!keys.contains(&&b"\x19"[..]));
        for pair in steps.windows(2) {
            if let [Write::Bytes(bytes), Write::Wait(wait)] = pair
                && bytes.as_slice() == CTRL_U
            {
                assert_eq!(*wait, CLEAR_STEP);
            }
        }
        assert_eq!(CLEAR_DELAY, Duration::from_millis(150));
        assert_eq!(CLEAR_STEP, Duration::from_millis(50));
        assert_eq!(CLEAR_SETTLE, Duration::from_millis(150));
        let waits: Duration = steps
            .iter()
            .filter_map(|step| match step {
                Write::Wait(wait) => Some(*wait),
                Write::Bytes(_) => None,
            })
            .sum();
        assert_eq!(waits, Duration::from_millis(900), "150 + 12*50 + 150 ms");
    }
}
