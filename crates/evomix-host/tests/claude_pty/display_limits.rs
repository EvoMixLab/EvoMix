//! The limits of the display order: batches held, messages open, finished messages remembered.

use crate::claude_pty::display::{DisplayOrder, Full, MAX_DONE, MAX_HELD, MAX_MESSAGES};
use crate::display::{batch, finished, in_session, in_turn, incomplete, push, text};

#[test]
fn a_message_that_holds_too_many_batches_is_given_out_marked_incomplete() {
    let mut order = DisplayOrder::default();
    for index in 1..=MAX_HELD as u64 {
        assert!(push(&mut order, batch("m", index, "x", false)).is_empty());
    }

    let given = push(&mut order, batch("m", MAX_HELD as u64 + 1, "x", false));

    assert_eq!(given, [incomplete("m")]);
}

#[test]
fn too_many_open_messages_are_refused_until_the_order_is_flushed() {
    let mut order = DisplayOrder::default();
    for number in 0..MAX_MESSAGES {
        assert!(push(&mut order, batch(&format!("m{number}"), 1, "x", false)).is_empty());
    }

    let refused = order.push(batch("one-more", 0, "x", false));

    assert_eq!(refused, Err(Full));
    assert_eq!(order.flush("s1").len(), MAX_MESSAGES);
    // The flushed turn is closed, so the refused message comes with the next turn.
    assert_eq!(
        push(&mut order, in_turn("t2", "one-more", 0, "x", true)),
        [text("one-more", "x"), finished("one-more")]
    );
}

#[test]
fn the_open_message_limit_is_per_session() {
    let mut order = DisplayOrder::default();
    for number in 0..MAX_MESSAGES {
        assert!(push(&mut order, batch(&format!("m{number}"), 1, "x", false)).is_empty());
    }

    // Another session still has room.
    assert!(push(&mut order, in_session("s2", "other", 1, "x", false)).is_empty());
    assert_eq!(order.push(batch("one-more", 0, "x", false)), Err(Full));
}

#[test]
fn finished_messages_are_forgotten_after_a_while() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        push(&mut order, batch("m0", 0, "A", true)),
        [text("m0", "A"), finished("m0")]
    );
    for number in 1..MAX_DONE {
        push(&mut order, batch(&format!("m{number}"), 0, "x", true));
    }
    // m0 is still remembered: its late batch is ignored.
    assert!(push(&mut order, batch("m0", 0, "late", false)).is_empty());

    push(&mut order, batch("m-last", 0, "x", true));

    // The oldest finished message was forgotten to keep the memory bounded.
    assert_eq!(
        push(&mut order, batch("m0", 0, "again", true)),
        [text("m0", "again"), finished("m0")]
    );
}

#[test]
fn the_largest_index_does_not_overflow() {
    let mut order = DisplayOrder::default();

    assert!(push(&mut order, batch("m", u64::MAX, "x", false)).is_empty());
    assert_eq!(
        push(&mut order, batch("m", 0, "A", true)),
        [text("m", "A"), finished("m")]
    );
}
