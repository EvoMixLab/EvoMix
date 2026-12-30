//! The ends of turns: flushing what waits, and ignoring what arrives late.

use crate::claude_pty::display::{Chunk, DisplayOrder};
use crate::display::{
    batch, finished, in_session, in_turn, incomplete, push, session_finished, session_incomplete,
    session_text, text,
};

#[test]
fn the_end_of_a_turn_closes_what_is_still_held() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        push(&mut order, batch("a", 0, "A", false)),
        [text("a", "A")]
    );
    // A hole: the batch at 1 never came, so the text at 2 is left to the transcript.
    assert!(push(&mut order, batch("a", 2, "C", false)).is_empty());
    assert_eq!(
        push(&mut order, batch("b", 0, "X", false)),
        [text("b", "X")]
    );
    assert!(push(&mut order, batch("b", 2, "Z", false)).is_empty());
    assert_eq!(
        push(&mut order, batch("c", 0, "Y", false)),
        [text("c", "Y")]
    );

    let rest = order.flush("s1");

    assert_eq!(rest, [incomplete("a"), incomplete("b"), incomplete("c")]);
    assert!(order.flush("s1").is_empty());
    // The messages are done: a late batch of one of them is ignored.
    assert!(push(&mut order, batch("a", 1, "late", false)).is_empty());
}

#[test]
fn a_final_marker_on_a_batch_that_went_out_is_ignored() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        push(&mut order, batch("m", 0, "A", false)),
        [text("m", "A")]
    );
    assert_eq!(
        push(&mut order, batch("m", 1, "B", false)),
        [text("m", "B")]
    );

    // The final marker repeats the index of a batch that went out already: it is a duplicate.
    assert!(push(&mut order, batch("m", 0, "A", true)).is_empty());
    assert_eq!(order.flush("s1"), [incomplete("m")]);
}

#[test]
fn a_repeated_final_marker_leaves_the_text_above_the_hole_to_the_transcript() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        push(&mut order, batch("m", 0, "A", false)),
        [text("m", "A")]
    );
    assert!(push(&mut order, batch("m", 2, "C", false)).is_empty());

    assert!(push(&mut order, batch("m", 0, "", true)).is_empty());
    assert_eq!(order.flush("s1"), [incomplete("m")]);
}

#[test]
fn a_flush_gives_out_only_the_messages_of_its_session() {
    let mut order = DisplayOrder::default();
    assert!(push(&mut order, in_session("s1", "a", 1, "A2", false)).is_empty());
    assert!(push(&mut order, in_session("s2", "b", 1, "B2", false)).is_empty());

    assert_eq!(order.flush("s1"), [incomplete("a")]);
    // s2 still waits, and a late batch of s1's finished message is ignored.
    assert!(push(&mut order, in_session("s1", "a", 0, "late", false)).is_empty());
    assert_eq!(order.flush("s2"), [session_incomplete("s2", "b")]);
    assert!(order.flush("s1").is_empty());
}

#[test]
fn a_batch_of_a_flushed_turn_is_ignored() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        push(&mut order, in_turn("t1", "a", 0, "A", false)),
        [text("a", "A")]
    );
    assert_eq!(order.flush("s1"), [incomplete("a")]);

    // A batch of that turn that arrived late is ignored, even for a message never seen.
    assert!(push(&mut order, in_turn("t1", "b", 0, "late", true)).is_empty());
    // The next turn is taken again.
    assert_eq!(
        push(&mut order, in_turn("t2", "b", 0, "X", true)),
        [text("b", "X"), finished("b")]
    );
}

#[test]
fn a_text_of_a_finished_message_is_not_shown_again_for_the_same_turn() {
    let mut order = DisplayOrder::default();
    push(&mut order, in_turn("t1", "a", 0, "A", true));
    push(&mut order, in_session("s2", "b", 0, "B", true));

    // s1's turn t1 is closed; the other session's turn is not affected.
    order.flush("s1");
    assert_eq!(
        push(&mut order, in_turn("t1", "c", 0, "late", true)),
        Vec::<Chunk>::new()
    );
    assert_eq!(
        push(&mut order, in_session("s2", "c", 0, "C", true)),
        [session_text("s2", "c", "C"), session_finished("s2", "c")]
    );
}
