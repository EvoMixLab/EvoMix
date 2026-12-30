//! Putting the `MessageDisplay` batches of a message in order.

use serde_json::json;

use crate::claude_pty::display::{Batch, Chunk, DisplayOrder, Full};

pub(crate) fn batch(message: &str, index: u64, delta: &str, last: bool) -> Batch {
    Batch {
        session_id: "s1".to_owned(),
        message_id: message.to_owned(),
        turn_id: "t1".to_owned(),
        index,
        last,
        delta: delta.to_owned(),
    }
}

pub(crate) fn in_session(
    session: &str,
    message: &str,
    index: u64,
    delta: &str,
    last: bool,
) -> Batch {
    Batch {
        session_id: session.to_owned(),
        ..batch(message, index, delta, last)
    }
}

pub(crate) fn in_turn(turn: &str, message: &str, index: u64, delta: &str, last: bool) -> Batch {
    Batch {
        turn_id: turn.to_owned(),
        ..batch(message, index, delta, last)
    }
}

pub(crate) fn text(message: &str, text: &str) -> Chunk {
    Chunk::Text {
        session_id: "s1".to_owned(),
        message_id: message.to_owned(),
        text: text.to_owned(),
    }
}

pub(crate) fn finished(message: &str) -> Chunk {
    Chunk::Finished {
        session_id: "s1".to_owned(),
        message_id: message.to_owned(),
    }
}

pub(crate) fn incomplete(message: &str) -> Chunk {
    Chunk::Incomplete {
        session_id: "s1".to_owned(),
        message_id: message.to_owned(),
    }
}

pub(crate) fn session_text(session: &str, message: &str, text: &str) -> Chunk {
    Chunk::Text {
        session_id: session.to_owned(),
        message_id: message.to_owned(),
        text: text.to_owned(),
    }
}

pub(crate) fn session_finished(session: &str, message: &str) -> Chunk {
    Chunk::Finished {
        session_id: session.to_owned(),
        message_id: message.to_owned(),
    }
}

pub(crate) fn session_incomplete(session: &str, message: &str) -> Chunk {
    Chunk::Incomplete {
        session_id: session.to_owned(),
        message_id: message.to_owned(),
    }
}

pub(crate) fn push(order: &mut DisplayOrder, batch: Batch) -> Vec<Chunk> {
    match order.push(batch) {
        Ok(chunks) => chunks,
        Err(Full) => panic!("the order is full"),
    }
}

#[test]
fn a_real_message_display_batch_is_read() {
    let line = json!({
        "cwd": "/work", "delta": "Hi", "final": true, "hook_event_name": "MessageDisplay",
        "index": 0, "message_id": "m-1", "prompt_id": "p-1", "session_id": "s-1",
        "transcript_path": "/work/t.jsonl", "turn_id": "t-1",
    });

    let parsed: Result<Batch, _> = serde_json::from_value(line);
    let Ok(batch) = parsed else {
        panic!("batch not read: {parsed:?}");
    };
    assert_eq!(batch.session_id, "s-1");
    assert_eq!(batch.message_id, "m-1");
    assert_eq!(batch.turn_id, "t-1");
    assert_eq!(batch.index, 0);
    assert!(batch.last);
    assert_eq!(batch.delta, "Hi");
}

#[test]
fn batches_in_order_go_out_as_they_come() {
    let mut order = DisplayOrder::default();

    assert_eq!(
        push(&mut order, batch("m", 0, "Hello ", false)),
        [text("m", "Hello ")]
    );
    assert_eq!(
        push(&mut order, batch("m", 1, "world.", true)),
        [text("m", "world."), finished("m")]
    );
}

#[test]
fn a_one_line_reply_ends_with_its_only_final_batch() {
    let mut order = DisplayOrder::default();

    assert_eq!(
        push(&mut order, batch("m", 0, "Short reply.", true)),
        [text("m", "Short reply."), finished("m")]
    );
}

#[test]
fn an_empty_final_batch_ends_the_message_after_the_text_before_it() {
    let mut order = DisplayOrder::default();

    // Claude Code can send the empty final batch before the one before it.
    assert!(push(&mut order, batch("m", 1, "", true)).is_empty());
    assert_eq!(
        push(&mut order, batch("m", 0, "Only line", false)),
        [text("m", "Only line"), finished("m")]
    );
}

#[test]
fn batches_that_arrive_early_wait_for_the_missing_ones() {
    let mut order = DisplayOrder::default();

    assert!(push(&mut order, batch("m", 2, "C", true)).is_empty());
    assert!(push(&mut order, batch("m", 1, "B", false)).is_empty());
    assert_eq!(
        push(&mut order, batch("m", 0, "A", false)),
        [
            text("m", "A"),
            text("m", "B"),
            text("m", "C"),
            finished("m")
        ]
    );
}

#[test]
fn the_measured_inversions_give_the_text_in_order() {
    let mut order = DisplayOrder::default();
    let mut seen = Vec::new();
    for index in 0..=8 {
        seen.extend(push(
            &mut order,
            batch("m", index, &format!("{index} "), false),
        ));
    }
    // 11 came before 10, and 9 before 10 too.
    assert!(push(&mut order, batch("m", 11, "11 ", false)).is_empty());
    let nine = push(&mut order, batch("m", 9, "9 ", false));
    assert_eq!(nine, [text("m", "9 ")]);
    seen.extend(nine);
    let ten = push(&mut order, batch("m", 10, "10 ", false));
    assert_eq!(ten, [text("m", "10 "), text("m", "11 ")]);
    seen.extend(ten);
    seen.extend(push(&mut order, batch("m", 12, "12", true)));

    let shown: String = seen
        .iter()
        .filter_map(|chunk| match chunk {
            Chunk::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(shown, "0 1 2 3 4 5 6 7 8 9 10 11 12");
    assert_eq!(seen.last(), Some(&finished("m")));
}

#[test]
fn a_final_batch_ends_the_message_and_drops_what_is_above_it() {
    let mut order = DisplayOrder::default();

    // The observed sequence: 11, 9, 10, then a final empty batch at 1, then 0.
    assert!(push(&mut order, batch("m", 11, "late", false)).is_empty());
    assert!(push(&mut order, batch("m", 9, "late", false)).is_empty());
    assert!(push(&mut order, batch("m", 10, "late", false)).is_empty());
    assert!(push(&mut order, batch("m", 1, "", true)).is_empty());
    assert_eq!(
        push(&mut order, batch("m", 0, "First", false)),
        [text("m", "First"), finished("m")]
    );
    assert!(order.flush("s1").is_empty());
}

#[test]
fn a_batch_above_the_final_index_is_ignored() {
    let mut order = DisplayOrder::default();
    assert_eq!(
        push(&mut order, batch("m", 0, "A", false)),
        [text("m", "A")]
    );
    assert!(push(&mut order, batch("m", 2, "", true)).is_empty());

    // Above the final batch, while the message still waits for the batch before it.
    assert!(push(&mut order, batch("m", 3, "late", false)).is_empty());

    assert_eq!(
        push(&mut order, batch("m", 1, "B", false)),
        [text("m", "B"), finished("m")]
    );
}

#[test]
fn a_repeated_batch_is_ignored() {
    let mut order = DisplayOrder::default();

    assert_eq!(
        push(&mut order, batch("m", 0, "A", false)),
        [text("m", "A")]
    );
    assert!(push(&mut order, batch("m", 0, "A", false)).is_empty());
    assert!(push(&mut order, batch("m", 2, "C", false)).is_empty());
    // A second copy of a batch that waits is ignored too.
    assert!(push(&mut order, batch("m", 2, "C", false)).is_empty());
    assert_eq!(
        push(&mut order, batch("m", 1, "B", false)),
        [text("m", "B"), text("m", "C")]
    );
    assert_eq!(
        push(&mut order, batch("m", 3, "D", true)),
        [text("m", "D"), finished("m")]
    );
    // A late copy of a batch of a finished message is ignored too.
    assert!(push(&mut order, batch("m", 3, "D", true)).is_empty());
    assert!(push(&mut order, batch("m", 4, "E", false)).is_empty());
    assert!(order.flush("s1").is_empty());
}

#[test]
fn messages_are_ordered_apart_from_each_other() {
    let mut order = DisplayOrder::default();

    assert_eq!(
        push(&mut order, batch("a", 0, "first", false)),
        [text("a", "first")]
    );
    assert!(push(&mut order, batch("b", 1, "later", false)).is_empty());
    assert_eq!(
        push(&mut order, batch("b", 0, "before", false)),
        [text("b", "before"), text("b", "later")]
    );
    assert_eq!(
        push(&mut order, batch("a", 1, " second", true)),
        [text("a", " second"), finished("a")]
    );
}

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
