//! The ends of turns: flushing what waits, and ignoring what arrives late.

use crate::claude_pty::display::{Chunk, DisplayOrder};
use crate::display::{batch, finished, in_prompt, incomplete, text};

#[test]
fn the_end_of_a_turn_closes_what_is_still_held() {
    let mut order = DisplayOrder::default();
    assert_eq!(order.push(batch("a", 0, "A", false)), [text("a", "A")]);
    // A hole: the batch at 1 never came, so the text at 2 is left to the transcript.
    assert!(order.push(batch("a", 2, "C", false)).is_empty());
    assert_eq!(order.push(batch("b", 0, "X", false)), [text("b", "X")]);
    assert!(order.push(batch("b", 2, "Z", false)).is_empty());
    assert_eq!(order.push(batch("c", 0, "Y", false)), [text("c", "Y")]);

    let rest = order.flush("p1");

    // Messages are given out in the order they started waiting.
    assert_eq!(rest, [incomplete("a"), incomplete("b"), incomplete("c")]);
    assert!(order.flush("p1").is_empty());
    // The messages are done: a late batch of one of them is ignored.
    assert!(order.push(batch("a", 1, "late", false)).is_empty());
}

#[test]
fn a_final_marker_on_a_batch_that_went_out_is_ignored() {
    let mut order = DisplayOrder::default();
    assert_eq!(order.push(batch("m", 0, "A", false)), [text("m", "A")]);
    assert_eq!(order.push(batch("m", 1, "B", false)), [text("m", "B")]);

    // The final marker repeats the index of a batch that went out already: it is a duplicate.
    assert!(order.push(batch("m", 0, "A", true)).is_empty());
    assert_eq!(order.flush("p1"), [incomplete("m")]);
}

#[test]
fn a_repeated_final_marker_leaves_the_text_above_the_hole_to_the_transcript() {
    let mut order = DisplayOrder::default();
    assert_eq!(order.push(batch("m", 0, "A", false)), [text("m", "A")]);
    assert!(order.push(batch("m", 2, "C", false)).is_empty());

    assert!(order.push(batch("m", 0, "", true)).is_empty());
    assert_eq!(order.flush("p1"), [incomplete("m")]);
}

#[test]
fn a_flush_closes_the_prompt_that_showed_batches_and_the_one_it_names() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        order.push(in_prompt("p1", "a", 0, "A", false)),
        [text("a", "A")]
    );
    assert_eq!(order.flush("p2"), [incomplete("a")]);

    // Both the prompt seen since the last flush and the one the flush names are closed.
    assert!(order.push(in_prompt("p1", "b", 0, "late", true)).is_empty());
    assert!(order.push(in_prompt("p2", "b", 0, "late", true)).is_empty());
    // The next prompt is taken again.
    assert_eq!(
        order.push(in_prompt("p3", "b", 0, "X", true)),
        [text("b", "X"), finished("b")]
    );
}

#[test]
fn a_flush_closes_a_prompt_that_showed_no_batch() {
    let mut order = DisplayOrder::default();

    assert!(order.flush("p9").is_empty());
    assert!(order.push(in_prompt("p9", "b", 0, "late", true)).is_empty());
    assert_eq!(
        order.push(in_prompt("p10", "b", 0, "X", true)),
        [text("b", "X"), finished("b")]
    );
}

#[test]
fn a_batch_of_a_flushed_prompt_is_ignored() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        order.push(in_prompt("t1", "a", 0, "A", false)),
        [text("a", "A")]
    );
    assert_eq!(order.flush("t1"), [incomplete("a")]);

    // A batch of that prompt that arrived late is ignored, even for a message never seen.
    assert!(order.push(in_prompt("t1", "b", 0, "late", true)).is_empty());
    // The next prompt is taken again.
    assert_eq!(
        order.push(in_prompt("t2", "b", 0, "X", true)),
        [text("b", "X"), finished("b")]
    );
}

#[test]
fn a_text_of_a_finished_message_is_not_shown_again_for_the_same_prompt() {
    let mut order = DisplayOrder::default();
    order.push(in_prompt("p1", "a", 0, "A", true));

    order.flush("p1");
    assert_eq!(
        order.push(in_prompt("p1", "c", 0, "late", true)),
        Vec::<Chunk>::new()
    );
    assert_eq!(
        order.push(in_prompt("p2", "c", 0, "C", true)),
        [text("c", "C"), finished("c")]
    );
}
