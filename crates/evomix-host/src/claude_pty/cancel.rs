//! The keys and pauses that cancel a running turn of Claude Code and clear its draft.

use std::time::Duration;

/// The key that takes a message the person typed while a turn ran back into the input box, so
/// that the Esc does not send it as the next turn.
pub const RECALL: &[u8] = b"\x1b[A";

/// The key that interrupts a running turn when it is written alone.
pub const INTERRUPT: &[u8] = b"\x1b";

/// Ctrl+U, which clears the line in Claude Code's input box. Ctrl+Y (`\x19`) must never be sent:
/// it pastes the text that Ctrl+U deleted back into the box.
pub const CLEAR_LINE: &[u8] = b"\x15";

/// How long to wait after [`RECALL`] before the Esc, as the specification asks.
pub const RECALL_DELAY: Duration = Duration::from_millis(150);

/// The default time [`cancel_plan`] waits for the turn to end after the Esc. The measured time from
/// `Esc` to `Interrupt` is 55 to 320 ms; a caller may pass another deadline.
pub const CANCEL_DEADLINE: Duration = Duration::from_secs(3);

/// How long to wait after the turn ended before the input box is cleared.
pub const CLEAR_DELAY: Duration = Duration::from_millis(150);

/// How many times Ctrl+U is sent, as the specification asks; pressing it in an empty box does no harm.
pub const CLEAR_PRESSES: usize = 12;

/// How long to wait between two Ctrl+U presses.
pub const CLEAR_GAP: Duration = Duration::from_millis(50);

/// How long the cleared input box settles before the next prompt is written. The specification
/// asks for 100 to 200 ms; the upper end is used.
pub const SETTLE: Duration = Duration::from_millis(200);

/// What waits in Claude Code's input box when the driver cancels a turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Queue {
    /// Nothing waits in the terminal: the Esc goes at once, as measured in 6 of 6 runs, and the
    /// default: the adapter refuses a second prompt while one runs, so the queue is empty.
    #[default]
    Empty,
    /// A message the person typed while the turn ran may wait in the terminal: `Up` takes it back
    /// into the input box first, so that the Esc does not send it as the next turn.
    MayHold,
}

/// One step of a cancel, in the order the driver does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CancelStep {
    /// Write these bytes to the terminal in one write.
    Write(Vec<u8>),
    /// Write [`INTERRUPT`] only if the turn still runs: the turn can end during the pause after
    /// [`RECALL`], and an Esc to an idle terminal opens Claude Code's rewind dialog.
    Interrupt,
    /// Wait this long.
    Wait(Duration),
    /// Wait for the turn to end, at most this long: the `Interrupt` hook, or a `Stop` or
    /// `StopFailure` hook that was already on its way. The driver replies `cancelled` here; when
    /// the deadline passes, it ends the process group instead, and there is no terminal left to clear.
    WaitForTurnEnd { deadline: Duration },
}

/// The complete steps that cancel a running turn and clear its draft, in order.
///
/// The driver watches for the turn's end hook itself, because a `Stop` or `StopFailure` that was
/// already on its way ends the turn too. The steps after [`CancelStep::WaitForTurnEnd`] run only
/// while the terminal is alive, and the next prompt is written only after they finished.
pub fn cancel_plan(queue: Queue, deadline: Duration) -> Vec<CancelStep> {
    let mut steps = Vec::new();
    if queue == Queue::MayHold {
        steps.push(CancelStep::Write(RECALL.to_vec()));
        steps.push(CancelStep::Wait(RECALL_DELAY));
    }
    steps.push(CancelStep::Interrupt);
    steps.push(CancelStep::WaitForTurnEnd { deadline });
    steps.push(CancelStep::Wait(CLEAR_DELAY));
    for number in 0..CLEAR_PRESSES {
        if number > 0 {
            steps.push(CancelStep::Wait(CLEAR_GAP));
        }
        steps.push(CancelStep::Write(CLEAR_LINE.to_vec()));
    }
    steps.push(CancelStep::Wait(SETTLE));
    steps
}
