//! What the driver sends to the terminal to cancel a running turn.

use std::time::Duration;

use crate::claude_pty::cancel::{
    CANCEL_DEADLINE, CLEAR_DELAY, CLEAR_GAP, CLEAR_LINE, CLEAR_PRESSES, CancelStep, INTERRUPT,
    Queue, RECALL, RECALL_DELAY, SETTLE, cancel_plan, draft_clear_plan,
};

#[test]
fn the_default_cancel_interrupts_at_once() {
    // The adapter rejects a second prompt while one runs, so nothing waits in the terminal.
    assert_eq!(Queue::default(), Queue::Empty);
    assert_eq!(
        cancel_plan(Queue::Empty, CANCEL_DEADLINE),
        [
            CancelStep::Write(INTERRUPT.to_vec()),
            CancelStep::WaitForTurnEnd {
                deadline: CANCEL_DEADLINE
            },
        ]
    );
    assert_eq!(INTERRUPT, b"\x1b");
    assert_eq!(CANCEL_DEADLINE, Duration::from_secs(3));
}

#[test]
fn the_deadline_is_the_callers() {
    let deadline = Duration::from_secs(7);

    assert_eq!(
        cancel_plan(Queue::Empty, deadline),
        [
            CancelStep::Write(INTERRUPT.to_vec()),
            CancelStep::WaitForTurnEnd { deadline },
        ]
    );
}

#[test]
fn a_cancel_with_a_message_waiting_recalls_it_first() {
    assert_eq!(
        cancel_plan(Queue::MayHold, CANCEL_DEADLINE),
        [
            CancelStep::Write(RECALL.to_vec()),
            CancelStep::Wait(RECALL_DELAY),
            CancelStep::Write(INTERRUPT.to_vec()),
            CancelStep::WaitForTurnEnd {
                deadline: CANCEL_DEADLINE
            },
        ]
    );
    assert_eq!(RECALL, b"\x1b[A");
    assert_eq!(RECALL_DELAY, Duration::from_millis(150));
}

#[test]
fn the_draft_is_cleared_after_the_interrupt() {
    let plan = draft_clear_plan();

    let mut expected = vec![CancelStep::Wait(Duration::from_millis(150))];
    for number in 0..12 {
        if number > 0 {
            expected.push(CancelStep::Wait(Duration::from_millis(50)));
        }
        expected.push(CancelStep::Write(vec![0x15]));
    }
    expected.push(CancelStep::Wait(Duration::from_millis(200)));
    assert_eq!(plan, expected);
    assert_eq!(CLEAR_LINE, b"\x15");
    assert_eq!(CLEAR_PRESSES, 12);
    assert_eq!(CLEAR_DELAY, Duration::from_millis(150));
    assert_eq!(CLEAR_GAP, Duration::from_millis(50));
    assert_eq!(SETTLE, Duration::from_millis(200));
}

#[test]
fn no_cancel_step_pastes_back_what_was_cleared() {
    // Ctrl+U moves the draft to Claude Code's kill ring, and Ctrl+Y would paste it back.
    let plans = [
        cancel_plan(Queue::Empty, CANCEL_DEADLINE),
        cancel_plan(Queue::MayHold, CANCEL_DEADLINE),
        draft_clear_plan(),
    ];
    for step in plans.into_iter().flatten() {
        if let CancelStep::Write(bytes) = step {
            assert!(!bytes.contains(&0x19), "{bytes:?}");
        }
    }
}
