//! What the driver sends to the terminal to cancel a running turn and clear its draft.

use std::time::Duration;

use crate::claude_pty::cancel::{
    CANCEL_DEADLINE, CLEAR_DELAY, CLEAR_GAP, CLEAR_LINE, CLEAR_PRESSES, CancelStep, INTERRUPT,
    Queue, RECALL, RECALL_DELAY, SETTLE, cancel_plan,
};

/// The steps that clear the draft after the turn ended: wait, press Ctrl+U twelve times, settle.
fn clearing() -> Vec<CancelStep> {
    let mut steps = vec![CancelStep::Wait(CLEAR_DELAY)];
    for number in 0..CLEAR_PRESSES {
        if number > 0 {
            steps.push(CancelStep::Wait(CLEAR_GAP));
        }
        steps.push(CancelStep::Write(CLEAR_LINE.to_vec()));
    }
    steps.push(CancelStep::Wait(SETTLE));
    steps
}

#[test]
fn the_default_cancel_interrupts_at_once_and_clears_the_draft() {
    // The adapter rejects a second prompt while one runs, so nothing waits in the terminal.
    assert_eq!(Queue::default(), Queue::Empty);
    let mut expected = vec![
        CancelStep::Interrupt,
        CancelStep::WaitForTurnEnd {
            deadline: CANCEL_DEADLINE,
        },
    ];
    expected.extend(clearing());
    assert_eq!(cancel_plan(Queue::Empty, CANCEL_DEADLINE), expected);
    assert_eq!(INTERRUPT, b"\x1b");
    assert_eq!(CANCEL_DEADLINE, Duration::from_secs(3));
}

#[test]
fn the_deadline_is_the_callers() {
    let deadline = Duration::from_secs(7);

    let plan = cancel_plan(Queue::Empty, deadline);

    assert_eq!(plan[0], CancelStep::Interrupt);
    assert_eq!(plan[1], CancelStep::WaitForTurnEnd { deadline });
}

#[test]
fn a_cancel_with_a_message_waiting_recalls_it_before_the_esc() {
    let plan = cancel_plan(Queue::MayHold, CANCEL_DEADLINE);

    assert_eq!(
        &plan[..4],
        [
            CancelStep::Write(RECALL.to_vec()),
            CancelStep::Wait(RECALL_DELAY),
            CancelStep::Interrupt,
            CancelStep::WaitForTurnEnd {
                deadline: CANCEL_DEADLINE
            },
        ]
    );
    assert_eq!(&plan[4..], clearing().as_slice());
    assert_eq!(RECALL, b"\x1b[A");
    assert_eq!(RECALL_DELAY, Duration::from_millis(150));
}

#[test]
fn the_draft_is_cleared_after_the_turn_ended() {
    assert_eq!(CLEAR_LINE, b"\x15");
    assert_eq!(CLEAR_PRESSES, 12);
    assert_eq!(CLEAR_DELAY, Duration::from_millis(150));
    assert_eq!(CLEAR_GAP, Duration::from_millis(50));
    assert_eq!(SETTLE, Duration::from_millis(200));
    let plan = cancel_plan(Queue::Empty, CANCEL_DEADLINE);
    let tail = &plan[plan.len() - clearing().len()..];
    assert_eq!(tail, clearing().as_slice());
}

#[test]
fn no_cancel_step_pastes_back_what_was_cleared() {
    // Ctrl+U moves the draft to Claude Code's kill ring, and Ctrl+Y would paste it back.
    for queue in [Queue::Empty, Queue::MayHold] {
        for step in cancel_plan(queue, CANCEL_DEADLINE) {
            if let CancelStep::Write(bytes) = step {
                assert!(!bytes.contains(&0x19), "{bytes:?}");
            }
        }
    }
}
