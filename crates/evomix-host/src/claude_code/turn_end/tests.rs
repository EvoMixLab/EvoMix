use std::time::Duration;

use super::*;

fn stop() -> TurnEndSignal {
    TurnEndSignal::Stop {
        last_assistant_message: None,
    }
}

fn interrupt() -> TurnEndSignal {
    TurnEndSignal::Interrupt {
        source: "user".to_owned(),
        reason: "stop".to_owned(),
        via: Some("terminal".to_owned()),
    }
}

fn open_turn() -> TurnState {
    let mut turn = TurnState::default();
    turn.begin();
    assert!(turn.open_text());
    turn
}

fn signal(end: Option<TurnEnd>) -> Option<EndKind> {
    match end {
        Some(TurnEnd::Signal { signal, .. }) => Some(EndKind::of_signal(&signal)),
        Some(TurnEnd::NotSaved { .. }) => Some(EndKind::Stop),
        _ => None,
    }
}

#[test]
fn a_stop_turn_ends_at_its_last_row_after_the_hook() {
    let mut turn = open_turn();
    let now = Instant::now();
    assert!(turn.hook_end(Some("p".to_owned()), stop(), now).is_none());
    assert!(
        turn.last_row(EndKind::Stop)
            .is_some_and(|end| matches!(end, TurnEnd::Signal { .. }))
    );
    assert!(turn.last_row(EndKind::Stop).is_none(), "a turn ends once");
}

#[test]
fn a_row_before_the_user_row_of_the_turn_ends_nothing() {
    let mut turn = TurnState::default();
    turn.begin();
    assert!(turn.last_row(EndKind::Stop).is_none());
    assert!(turn.open_text());
    assert!(turn.last_row(EndKind::Stop).is_none());
    turn.abandon();
    assert!(turn.last_row(EndKind::Stop).is_none(), "no turn runs");
}

#[test]
fn a_stop_without_its_row_is_not_saved_five_seconds_after_state_done() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.state_working();
    turn.hook_end(Some("p".to_owned()), stop(), now);
    assert_eq!(turn.deadline(), None, "state=done has not come");
    turn.state_done(now + Duration::from_millis(250));
    let deadline = turn.deadline();
    assert_eq!(
        deadline,
        Some(now + Duration::from_millis(250) + NOT_SAVED_WAIT)
    );
    assert!(turn.expire(now + Duration::from_secs(5)).is_none());
    let end = turn.expire(deadline.unwrap_or(now));
    assert!(matches!(end, Some(TurnEnd::NotSaved { .. })));
    assert!(turn.expire(now + Duration::from_secs(60)).is_none(), "once");
}

#[test]
fn a_row_before_state_done_keeps_the_turn_from_not_saved() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.state_working();
    turn.hook_end(None, stop(), now);
    assert!(turn.last_row(EndKind::Stop).is_some());
    turn.state_done(now);
    assert_eq!(turn.deadline(), None);
}

#[test]
fn an_interrupt_ends_without_its_row_after_half_a_second() {
    let mut turn = open_turn();
    let now = Instant::now();
    assert!(turn.hook_end(None, interrupt(), now).is_none());
    assert_eq!(turn.deadline(), Some(now + LAST_ROW_WAIT));
    assert!(signal(turn.expire(now + Duration::from_millis(499))).is_none());
    let end = turn.expire(now + LAST_ROW_WAIT);
    assert_eq!(signal(end), Some(EndKind::Interrupt));
}

#[test]
fn an_interrupt_ends_at_its_harness_row() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.hook_end(None, interrupt(), now);
    assert!(turn.last_row(EndKind::Interrupt).is_some());
    assert_eq!(turn.deadline(), None);
    assert!(turn.expire(now + Duration::from_secs(60)).is_none());
}

#[test]
fn a_row_of_another_kind_waits_for_its_own_hook() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.hook_end(None, stop(), now);
    // A harness row of the turn before stands before the turn's user row in the real file;
    // one after it is not the end of a Stop turn.
    assert!(turn.last_row(EndKind::Interrupt).is_none());
    assert!(
        turn.last_row(EndKind::Stop).is_none(),
        "only the first row counts"
    );
}

#[test]
fn a_state_done_report_before_its_stop_hook_still_counts() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.state_working();
    turn.state_done(now);
    assert_eq!(turn.deadline(), None, "no hook says how the turn ends yet");
    turn.hook_end(None, stop(), now + Duration::from_millis(20));
    assert_eq!(turn.deadline(), Some(now + NOT_SAVED_WAIT));
}

#[test]
fn a_state_done_report_counts_nothing_for_an_interrupt_or_a_new_turn() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.state_working();
    turn.state_done(now);
    turn.hook_end(None, interrupt(), now);
    assert_eq!(turn.deadline(), Some(now + LAST_ROW_WAIT));

    let mut next = open_turn();
    next.state_done(now);
    assert_eq!(next.deadline(), None, "a report of the turn before is gone");
    next.begin();
    next.open_text();
    next.hook_end(None, stop(), now);
    assert_eq!(next.deadline(), None);
}

#[test]
fn a_state_done_without_state_working_before_it_counts_for_nothing() {
    let mut turn = open_turn();
    let now = Instant::now();
    // The done report of the turn before can arrive after this turn began.
    turn.state_done(now);
    turn.hook_end(Some("p".to_owned()), stop(), now);
    assert_eq!(turn.deadline(), None, "the stale report set no limit");
    assert!(turn.expire(now + Duration::from_secs(60)).is_none());

    turn.state_working();
    turn.state_done(now + Duration::from_millis(250));
    assert_eq!(
        turn.deadline(),
        Some(now + Duration::from_millis(250) + NOT_SAVED_WAIT)
    );
}

#[test]
fn a_new_turn_forgets_the_state_working_of_the_one_before() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.state_working();
    turn.abandon();
    turn.begin();
    assert!(turn.open_text());
    turn.state_done(now);
    turn.hook_end(Some("p".to_owned()), stop(), now);
    assert_eq!(turn.deadline(), None);
}

#[test]
fn an_unreadable_line_opens_the_turn_when_its_user_row_could_not_be_read() {
    let mut turn = TurnState::default();
    turn.begin();
    assert!(
        turn.unreadable_line(),
        "the unreadable line may be the turn's user row"
    );
    assert!(turn.text_open(), "rows after it belong to the turn");
    let now = Instant::now();
    turn.hook_end(Some("p".to_owned()), stop(), now);
    assert!(
        turn.last_row(EndKind::Stop).is_some(),
        "the turn ends at its last row"
    );
    assert_eq!(turn.finish(), 1, "the line is counted");
}

#[test]
fn an_unreadable_line_after_the_user_row_only_counts() {
    let mut turn = open_turn();
    assert!(!turn.unreadable_line());
    assert_eq!(turn.finish(), 1);
}

#[test]
fn a_user_row_opens_the_text_without_a_running_turn_and_its_last_row_closes_it() {
    let mut turn = TurnState::default();
    assert!(
        turn.open_text(),
        "a turn Claude Code started itself opens its text"
    );
    assert!(turn.text_open(), "rows after its user row belong to it");
    assert!(
        turn.last_row(EndKind::Stop).is_none(),
        "no turn of EvoMix ends"
    );
    assert!(
        !turn.text_open(),
        "the last row closes the text, so a late row counts for nothing"
    );
}

#[test]
fn the_end_of_a_turn_closes_its_text() {
    let mut finished = open_turn();
    finished.finish();
    assert!(
        !finished.text_open(),
        "a late row after the end counts for nothing"
    );
    let mut abandoned = open_turn();
    abandoned.abandon();
    assert!(!abandoned.text_open());
}

#[test]
fn the_last_row_of_a_turn_closes_its_text() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.hook_end(Some("p".to_owned()), stop(), now);
    assert!(turn.last_row(EndKind::Stop).is_some());
    assert!(
        !turn.text_open(),
        "a row after the last row counts for nothing"
    );
}

#[test]
fn a_turn_that_runs_out_of_time_closes_its_text() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.hook_end(Some("p".to_owned()), interrupt(), now);
    let deadline = turn.deadline().unwrap_or(now);
    assert!(turn.expire(deadline).is_some());
    assert!(!turn.text_open());
}

#[test]
fn a_text_that_opens_after_the_last_row_stays_open_at_finish() {
    let mut turn = open_turn();
    let now = Instant::now();
    turn.hook_end(Some("p".to_owned()), stop(), now);
    assert!(turn.last_row(EndKind::Stop).is_some());
    assert!(!turn.text_open());
    assert!(
        turn.open_text(),
        "a text Claude Code started itself opens after the last row"
    );
    assert_eq!(turn.finish(), 0);
    assert!(
        turn.text_open(),
        "finish closes only the text of the turn that ended"
    );
}

#[test]
fn a_cancel_before_the_message_is_accepted_is_pending_until_it_is_accepted() {
    let mut turn = TurnState::default();
    turn.begin();
    assert_eq!(turn.cancel_phase(), CancelPhase::Pending);
    turn.mark_accepted();
    assert_eq!(turn.cancel_phase(), CancelPhase::Live);
    turn.abandon();
    assert_eq!(turn.cancel_phase(), CancelPhase::Idle);
}

#[test]
fn a_cancel_after_a_stopped_turn_still_finds_it_over_and_after_a_normal_one_idle() {
    let now = Instant::now();
    let mut stopped = open_turn();
    stopped.mark_accepted();
    assert!(stopped.hook_end(None, interrupt(), now).is_none());
    assert_eq!(stopped.cancel_phase(), CancelPhase::Over);
    stopped.finish();
    assert_eq!(
        stopped.cancel_phase(),
        CancelPhase::Over,
        "a stopped turn can still hold a draft"
    );

    let mut normal = open_turn();
    normal.mark_accepted();
    assert!(normal.hook_end(None, stop(), now).is_none());
    assert!(normal.last_row(EndKind::Stop).is_some());
    normal.finish();
    assert_eq!(normal.cancel_phase(), CancelPhase::Idle);
}

#[test]
fn a_last_row_of_other_work_whose_hook_was_dropped_closes_its_text_and_ends_no_prompt() {
    let mut turn = TurnState::default();
    assert!(turn.open_text(), "other work opened its text");
    let now = Instant::now();
    assert!(
        turn.hook_end(Some("own".to_owned()), stop(), now).is_none(),
        "no turn of EvoMix runs, so the hook is dropped"
    );
    turn.begin();
    let end = turn.last_row(EndKind::Stop);
    assert!(
        matches!(end, Some(TurnEnd::Signal { .. })),
        "the row ends the other work, so the client hears of it: {end:?}"
    );
    assert!(!turn.text_open(), "the other work's text is closed");
    assert!(turn.open_text(), "the message's row opens its own text");
    assert!(
        turn.hook_end(Some("p".to_owned()), stop(), now).is_none(),
        "the hook of the message's turn waits for its last row"
    );
    assert!(matches!(
        turn.last_row(EndKind::Stop),
        Some(TurnEnd::Signal { .. })
    ));
}

#[test]
fn an_end_hook_of_other_work_after_the_prompt_began_still_ends_that_work() {
    let mut turn = TurnState::default();
    assert!(turn.open_text());
    turn.begin();
    let now = Instant::now();
    assert!(turn.hook_end(Some("own".to_owned()), stop(), now).is_none());
    assert!(matches!(
        turn.last_row(EndKind::Stop),
        Some(TurnEnd::Signal { .. })
    ));
}

#[test]
fn the_messages_own_row_makes_the_open_text_the_turns() {
    let mut turn = TurnState::default();
    assert!(turn.open_text());
    turn.begin();
    turn.claim_text();
    assert!(turn.last_row(EndKind::Stop).is_none());
    assert!(
        turn.text_open(),
        "a row of the turn keeps its text open until its hook comes"
    );
}

#[test]
fn an_end_of_other_work_before_acceptance_is_told_to_the_prompt() {
    let mut turn = open_turn();
    let now = Instant::now();
    assert!(!turn.mark_accepted(), "the turn runs on");
    assert!(turn.hook_end(Some("own".to_owned()), stop(), now).is_none());
    assert!(turn.last_row(EndKind::Stop).is_some());
    assert!(
        turn.mark_accepted(),
        "the end came before the message was accepted"
    );
}

#[test]
fn a_cancel_after_a_stop_hook_while_the_turn_goes_on_is_live_until_the_last_row() {
    let mut turn = open_turn();
    turn.mark_accepted();
    assert!(turn.hook_end(None, stop(), Instant::now()).is_none());
    assert_eq!(turn.cancel_phase(), CancelPhase::Live);
    assert!(turn.last_row(EndKind::Stop).is_some());
    assert_eq!(turn.cancel_phase(), CancelPhase::Idle);
}
