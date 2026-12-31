//! The limits of the display order: batches held, messages waiting, finished messages remembered.

use crate::claude_pty::display::{DisplayOrder, MAX_DONE, MAX_HELD, MAX_MESSAGES};
use crate::display::{batch, finished, incomplete, text};

#[test]
fn a_message_that_holds_too_many_batches_is_given_out_marked_incomplete() {
    let mut order = DisplayOrder::default();
    for index in 1..=MAX_HELD as u64 {
        assert!(order.push(batch("m", index, "x", false)).is_empty());
    }

    let given = order.push(batch("m", MAX_HELD as u64 + 1, "x", false));

    assert_eq!(given, [incomplete("m")]);
}

#[test]
fn a_batch_that_fills_a_hole_does_not_end_the_message() {
    let mut order = DisplayOrder::default();
    for index in 2..=MAX_HELD as u64 + 1 {
        assert!(order.push(batch("m", index, "x", false)).is_empty());
    }

    // The held batches are at the limit, but the batch at 0 fills a hole and adds none.
    assert_eq!(order.push(batch("m", 0, "A", false)), [text("m", "A")]);
}

#[test]
fn the_longest_waiting_message_is_given_out_when_too_many_wait() {
    let mut order = DisplayOrder::default();
    for number in 0..MAX_MESSAGES {
        assert!(
            order
                .push(batch(&format!("m{number}"), 1, "x", false))
                .is_empty()
        );
    }

    let given = order.push(batch("one-more", 0, "y", true));

    // The message that waited longest ends as incomplete; the new one is taken.
    assert_eq!(
        given,
        [
            incomplete("m0"),
            text("one-more", "y"),
            finished("one-more")
        ]
    );
    // The message that was given out is done: a late batch of it is ignored.
    assert!(order.push(batch("m0", 0, "late", false)).is_empty());
}

#[test]
fn finished_messages_are_forgotten_after_a_while() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        order.push(batch("m0", 0, "A", true)),
        [text("m0", "A"), finished("m0")]
    );
    for number in 1..MAX_DONE {
        order.push(batch(&format!("m{number}"), 0, "x", true));
    }
    // m0 is still remembered: its late batch is ignored.
    assert!(order.push(batch("m0", 0, "late", false)).is_empty());

    order.push(batch("m-last", 0, "x", true));

    // The oldest finished message was forgotten to keep the memory bounded.
    assert_eq!(
        order.push(batch("m0", 0, "again", true)),
        [text("m0", "again"), finished("m0")]
    );
}

#[test]
fn the_largest_index_does_not_overflow() {
    let mut order = DisplayOrder::default();

    assert!(order.push(batch("m", u64::MAX, "x", false)).is_empty());
    assert_eq!(
        order.push(batch("m", 0, "A", true)),
        [text("m", "A"), finished("m")]
    );
}
