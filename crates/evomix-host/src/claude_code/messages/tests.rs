use std::time::Duration;

use super::*;

fn at(base: Instant, millis: u64) -> Instant {
    base + Duration::from_millis(millis)
}

fn chunk_of(message_id: &str, text: &str) -> Outgoing {
    chunk(message_id, text)
}

#[test]
fn a_shown_message_matches_its_answer_by_its_text() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    assert_eq!(messages.shown("m1", "Hello "), [chunk_of("m1", "Hello ")]);
    assert_eq!(messages.shown("m1", "world"), [chunk_of("m1", "world")]);
    assert!(messages.finished("m1", t0).is_empty());
    assert!(messages.answer_text("msg1", "Hello world", t0).is_empty());
    assert!(
        messages.turn_end(true, false).is_empty(),
        "matched: nothing withdrawn"
    );
}

#[test]
fn the_rest_of_an_answer_fills_a_message_that_missed_batches() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Kept ");
    assert!(
        messages
            .answer_text("msg1", "Kept lost text.", t0)
            .is_empty()
    );
    assert_eq!(
        messages.turn_end(true, false),
        [chunk_of("m1", "lost text.")]
    );
}

#[test]
fn the_rest_of_an_answer_goes_out_once() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Kept ");
    messages.answer_text("msg1", "Kept lost text.", t0);
    assert_eq!(
        messages.turn_end(true, false),
        [chunk_of("m1", "lost text.")]
    );
    assert!(messages.turn_end(true, false).is_empty(), "sent once");
    assert!(
        messages.shown("m1", " text.").is_empty(),
        "a batch after the rest is ignored"
    );
}

#[test]
fn an_answer_without_a_message_goes_out_alone_after_a_second() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    assert!(messages.answer_text("msg1", "alone", t0).is_empty());
    assert_eq!(messages.next_deadline(), Some(at(t0, 1000)));
    assert!(messages.due(at(t0, 999)).is_empty());
    assert_eq!(messages.due(at(t0, 1000)), [chunk_of("msg1", "alone")]);
    assert_eq!(messages.next_deadline(), None);
    assert!(messages.turn_end(true, false).is_empty());
}

#[test]
fn an_answer_without_a_message_goes_out_before_the_next_message() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m0", "first");
    messages.finished("m0", t0);
    assert!(messages.answer_text("msgA", "another", t0).is_empty());
    assert_eq!(
        messages.shown("m1", "done after"),
        [chunk_of("msgA", "another"), chunk_of("m1", "done after")]
    );
    assert_eq!(
        messages.answer_text("msgB", "done after", t0),
        [withdrawn("m0")]
    );
    assert!(messages.finished("m1", t0).is_empty());
    assert!(messages.turn_end(true, false).is_empty());
}

#[test]
fn answers_skipped_before_a_match_go_out_before_the_matching_message() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.answer_text("msgA", "skipped", t0);
    messages.answer_text("msgB", "second", t0);
    assert_eq!(
        messages.shown("m1", "second"),
        [chunk_of("msgA", "skipped"), chunk_of("m1", "second")]
    );
    messages.finished("m1", t0);
    assert!(messages.turn_end(true, false).is_empty());
}

#[test]
fn a_complete_message_without_an_answer_is_withdrawn_when_a_later_message_matches() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m0", "line 1\n");
    messages.finished("m0", t0);
    messages.shown("m1", "line 1\n");
    assert_eq!(
        messages.shown("m1", "line 2\n"),
        [chunk_of("m1", "line 2\n")]
    );
    assert_eq!(
        messages.answer_text("msg1", "line 1\nline 2\n", t0),
        [withdrawn("m0")]
    );
    assert!(messages.finished("m1", t0).is_empty());
    assert!(messages.turn_end(true, false).is_empty());
}

#[test]
fn a_complete_message_stays_after_an_error_or_a_stop() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m0", "partial");
    messages.finished("m0", t0);
    assert!(messages.turn_end(false, false).is_empty());
    let mut again = Messages::default();
    again.shown("m0", "partial");
    again.finished("m0", t0);
    assert_eq!(again.turn_end(true, false), [withdrawn("m0")]);
}

#[test]
fn the_transcript_answer_goes_out_at_a_normal_end_and_the_broken_message_is_withdrawn() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m0", "line 1\n");
    messages.finished("m0", t0);
    assert!(
        messages
            .answer_text("msg_whole", "line 1\nline 2\n", t0)
            .is_empty()
    );
    assert_eq!(
        messages.turn_end(true, false),
        [withdrawn("m0"), chunk_of("msg_whole", "line 1\nline 2\n")]
    );
}

#[test]
fn batches_of_an_answer_already_sent_are_ignored() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.answer_text("msg1", "the answer", t0);
    assert_eq!(messages.due(at(t0, 1000)), [chunk_of("msg1", "the answer")]);
    assert!(messages.shown("d1", "the answer").is_empty());
    assert!(messages.shown("d1", " more").is_empty());
    assert!(messages.finished("d1", t0).is_empty());
    assert!(messages.turn_end(true, false).is_empty());
}

#[test]
fn one_answer_with_several_text_blocks_is_one_message() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("d1", "first ");
    messages.shown("d1", "second");
    messages.finished("d1", t0);
    assert!(messages.answer_text("msg1", "first ", t0).is_empty());
    assert!(messages.answer_text("msg1", "second", t0).is_empty());
    assert!(messages.turn_end(true, false).is_empty());

    let mut alone = Messages::default();
    alone.answer_text("msg1", "first ", t0);
    alone.answer_text("msg1", "second", t0);
    assert_eq!(alone.due(at(t0, 1000)), [chunk_of("msg1", "first second")]);
}

#[test]
fn a_message_that_completed_before_its_answer_matches_by_equality() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Hello");
    messages.finished("m1", t0);
    assert!(messages.answer_text("msg1", "Hello", t0).is_empty());
    assert!(messages.turn_end(true, false).is_empty());
}

#[test]
fn a_message_matched_by_its_beginning_is_withdrawn_when_it_ends_differently() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Hel");
    assert!(messages.answer_text("msg1", "Hello", t0).is_empty());
    messages.shown("m1", "p");
    assert!(messages.finished("m1", at(t0, 10)).is_empty());
    assert_eq!(
        messages.turn_end(true, false),
        [withdrawn("m1"), chunk_of("msg1", "Hello")]
    );
}

#[test]
fn an_answer_that_grows_until_it_matches_a_complete_message_is_matched() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Hello");
    messages.finished("m1", t0);
    assert!(messages.answer_text("msg1", "Hel", t0).is_empty());
    assert!(messages.answer_text("msg1", "lo", t0).is_empty());
    assert!(messages.turn_end(true, false).is_empty());
}

#[test]
fn a_shown_message_longer_than_its_answer_stays_after_an_error() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    let full = "line 0\nline 1\nline 2\nline 0\n";
    messages.shown("m1", full);
    messages.finished("m1", t0);
    // The transcript has only the complete blocks of an answer that broke off.
    assert!(
        messages
            .answer_text("a1", "line 0\nline 1\nline 2\n", t0)
            .is_empty()
    );
    assert!(
        messages.turn_end(false, false).is_empty(),
        "the message stays as it is and the answer is not sent again"
    );
    assert_eq!(messages.next_deadline(), None);
}

#[test]
fn an_answer_freed_again_goes_out_before_a_later_due_one() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    assert!(messages.answer_text("a1", "one", t0).is_empty());
    messages.shown("m1", "on");
    messages.shown("m1", "e!");
    // The complete message disagrees with its answer, so the answer waits again from now on.
    assert!(messages.finished("m1", at(t0, 500)).is_empty());
    assert!(messages.answer_text("a2", "two", t0).is_empty());
    assert_eq!(
        messages.due(at(t0, 1000)),
        [chunk_of("a1", "one"), chunk_of("a2", "two")]
    );
    assert!(messages.due(at(t0, 2000)).is_empty());
}

#[test]
fn a_turn_with_an_unreadable_line_takes_no_message_back() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Gone?");
    messages.finished("m1", t0);
    assert!(
        messages.turn_end(true, true).is_empty(),
        "the missing line can be the message's answer"
    );
}

#[test]
fn another_block_shows_its_type_in_brackets_and_does_not_count_in_the_comparison() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Hello world");
    messages.finished("m1", t0);
    assert!(messages.answer_text("msg1", "Hello ", t0).is_empty());
    assert!(messages.answer_other("msg1", "[image]", t0).is_empty());
    assert!(messages.answer_text("msg1", "world", t0).is_empty());
    assert_eq!(
        messages.turn_end(true, false),
        [chunk_of("m1", "[image]")],
        "matched on the text blocks, and the bracketed type is still shown"
    );
}

#[test]
fn an_answer_without_a_message_shows_its_other_blocks_in_order() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.answer_text("msg1", "Look: ", t0);
    messages.answer_other("msg1", "[image]", t0);
    messages.answer_text("msg1", " done.", t0);
    assert_eq!(
        messages.due(at(t0, 1000)),
        [chunk_of("msg1", "Look: [image] done.")]
    );
}

#[test]
fn a_diverging_display_does_not_cut_into_a_character_of_the_answer() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "H");
    assert!(messages.answer_text("msg1", "Héllo", t0).is_empty());
    // The display goes on differently from the transcript: the transcript answer goes out.
    messages.shown("m1", "x");
    assert_eq!(
        messages.turn_end(true, false),
        [withdrawn("m1"), chunk_of("msg1", "Héllo")],
        "the transcript counts, and the wrong display is taken back"
    );
}

#[test]
fn an_unfinished_message_that_does_not_match_its_answer_is_withdrawn_at_a_normal_end() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Hx");
    assert!(messages.answer_text("msg1", "Héllo", t0).is_empty());
    assert_eq!(
        messages.turn_end(true, false),
        [withdrawn("m1"), chunk_of("msg1", "Héllo")],
        "the message never completed and the transcript does not begin with it"
    );
}

#[test]
fn a_contradicted_display_stays_when_a_line_is_unreadable() {
    let t0 = Instant::now();
    let mut messages = Messages::default();
    messages.shown("m1", "Hel");
    assert!(messages.answer_text("msg1", "Hello", t0).is_empty());
    messages.shown("m1", "p");
    assert_eq!(
        messages.turn_end(true, true),
        [chunk_of("msg1", "Hello")],
        "the missing line can be the message's answer, so the display stays"
    );
    assert!(
        messages.turn_end(false, false).is_empty(),
        "a later end, as when Claude Code has ended, sends the answer once"
    );
}
