//! Messages: what Claude Code is asked, and what its answers to the prompts tell about them.

use evomix_host::{Event, Part};
use serde_json::{Value, json};

use crate::TestResult;
use crate::talk::{Talk, failed, prompt, ready};

const REFUSAL: &str = "a slash command runs without a hook and can open a menu nobody sees";
const UNREADABLE_TURN: &str = "Claude Code ended a message in a way that EvoMix cannot read.\n\
    If it happens again, update EvoMix.\n";

fn blocked_by(detail: &str) -> Value {
    let data = json!({"kind": "blocked_by_hook", "detail": detail});
    json!({"code": -31000, "message": "Blocked by a hook", "data": data})
}

fn blocked(first: u64, through: u64, reason: &str) -> Event {
    Event::Blocked {
        first,
        through,
        reason: reason.to_owned(),
    }
}

fn sent(text: &str) -> TestResult<Talk> {
    let mut talk = ready()?;
    talk.send(text);
    talk.take_lines()?;
    Ok(talk)
}

#[test]
fn a_message_is_sent_as_a_prompt_with_one_text_block() -> TestResult {
    let mut talk = ready()?;
    talk.send("hello");
    assert_eq!(talk.take_lines()?, [prompt(3, "hello")]);
    assert!(talk.take_events().is_empty());
    Ok(())
}

#[test]
fn a_text_of_several_messages_is_one_prompt_and_is_taken_by_its_last_number() -> TestResult {
    let mut talk = ready()?;
    talk.send_together(&["first", "second"]);
    assert_eq!(talk.take_lines()?, [prompt(3, "first\n\nsecond")]);
    talk.taken();
    assert_eq!(talk.take_events(), [Event::Taken { through: 2 }]);
    Ok(())
}

#[test]
fn a_taken_message_is_reported_by_its_number_and_any_stop_reason_ends_the_turn() -> TestResult {
    for reason in [
        "end_turn",
        "max_tokens",
        "max_turn_requests",
        "refusal",
        "cancelled",
    ] {
        let mut talk = sent("hello")?;
        talk.taken();
        talk.stop(3, reason);
        let events = [Event::Taken { through: 1 }, Event::Waiting];
        assert_eq!(talk.take_events(), events, "{reason}");
        assert!(!talk.start_again, "{reason}");
    }
    Ok(())
}

#[test]
fn texts_are_taken_in_order_and_waiting_comes_after_the_last_turn() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    talk.send("two");
    talk.take_lines()?;
    talk.taken();
    talk.taken();
    talk.stop(3, "end_turn");
    let taken = [Event::Taken { through: 1 }, Event::Taken { through: 2 }];
    assert_eq!(talk.take_events(), taken);
    talk.stop(4, "end_turn");
    assert_eq!(talk.take_events(), [Event::Waiting]);
    Ok(())
}

#[test]
fn a_turn_that_ends_without_taking_its_message_says_so_and_starts_again() -> TestResult {
    let mut talk = sent("hello")?;
    talk.stop(3, "end_turn");
    let reason = "Claude Code did not take the message.\nSend the message again.";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn a_cancelled_turn_takes_back_a_message_it_has_not_taken_without_a_failure() -> TestResult {
    let mut talk = sent("hello")?;
    talk.stop(3, "cancelled");
    assert_eq!(talk.take_events(), [Event::Waiting]);
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn a_message_that_a_hook_blocks_is_blocked_and_the_session_goes_on() -> TestResult {
    let mut talk = sent("hello")?;
    talk.fail(3, blocked_by("no secrets"));
    let reason = "A hook in your Claude Code settings has blocked the message.\n\
        Change the message or the hook.\nno secrets";
    assert_eq!(talk.take_events(), [blocked(1, 1, reason), Event::Waiting]);
    assert!(!talk.start_again);
    Ok(())
}

#[test]
fn messages_blocked_together_are_reported_by_their_first_and_last_number() -> TestResult {
    let mut talk = ready()?;
    talk.send_together(&["first", "second"]);
    talk.take_lines()?;
    talk.fail(3, blocked_by("no secrets"));
    let reason = "A hook in your Claude Code settings has blocked several messages.\n\
        Claude Code got them as one text. Send them one by one, or change the hook.\nno secrets";
    assert_eq!(talk.take_events(), [blocked(1, 2, reason), Event::Waiting]);
    Ok(())
}

#[test]
fn a_message_for_a_session_that_is_gone_starts_again() -> TestResult {
    let mut talk = sent("hello")?;
    let error =
        json!({"code": -32002, "message": "Session not found", "data": {"sessionId": "s1"}});
    talk.fail(3, error);
    let reason = "Claude Code cannot go on with this session.\n\
        Send the message again, or start a new session.\nSession not found";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn an_answer_to_a_prompt_that_cannot_be_read_says_so_and_starts_again() -> TestResult {
    let mut talk = sent("hello")?;
    talk.receive(json!({"jsonrpc": "2.0", "id": 3, "result": {"stopReason": "invented"}}));
    let events = talk.take_events();
    let [Event::Failed(reason), Event::Waiting] = events.as_slice() else {
        panic!("a failure and then waiting, not {events:?}");
    };
    assert!(reason.starts_with(UNREADABLE_TURN), "{reason}");
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn after_a_dropped_text_nothing_is_told_about_the_texts_after_it() -> TestResult {
    let mut talk = ready()?;
    talk.send("first");
    talk.send("second");
    talk.take_lines()?;
    talk.stop(3, "cancelled");
    assert!(talk.start_again);
    talk.taken();
    assert!(talk.take_events().is_empty(), "nothing is told");
    talk.stop(4, "end_turn");
    assert_eq!(talk.take_events(), [Event::Waiting]);
    Ok(())
}

#[test]
fn a_taken_notice_without_a_message_on_the_way_starts_again() -> TestResult {
    let mut talk = ready()?;
    talk.taken();
    let reason = "Claude Code took a message that EvoMix did not send.\n\
        If it happens again, update EvoMix.";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    assert!(talk.start_again);
    Ok(())
}

#[test]
fn a_refused_message_is_blocked_and_the_next_one_goes_alone() -> TestResult {
    let mut talk = sent("/foo")?;
    talk.fail(3, json!({"code": -32602, "message": REFUSAL}));
    let reason = format!(
        "EvoMix cannot send this message to Claude Code.\n\
         Change the message, and then send it again.\n{REFUSAL}"
    );
    assert_eq!(talk.take_events(), [blocked(1, 1, &reason), Event::Waiting]);
    assert!(!talk.start_again, "the session goes on");
    talk.send("hello");
    assert_eq!(talk.take_lines()?, [prompt(4, "hello")], "sent alone");
    talk.taken();
    talk.stop(4, "end_turn");
    assert_eq!(
        talk.take_events(),
        [Event::Taken { through: 2 }, Event::Waiting]
    );
    Ok(())
}

#[test]
fn a_refused_text_of_several_messages_is_blocked_with_their_numbers() -> TestResult {
    let mut talk = ready()?;
    talk.send_together(&["/foo", "bar"]);
    talk.take_lines()?;
    talk.fail(3, json!({"code": -32602, "message": REFUSAL}));
    let reason = format!(
        "EvoMix cannot send these messages to Claude Code.\n\
         Claude Code would get them as one text. Send them one by one, or change the first one.\n\
         {REFUSAL}"
    );
    assert_eq!(talk.take_events(), [blocked(1, 2, &reason), Event::Waiting]);
    assert!(!talk.start_again, "the session goes on");
    Ok(())
}

#[test]
fn a_file_with_a_mention_is_sent_as_its_address() -> TestResult {
    let mut talk = ready()?;
    talk.send_parts(&[Part::File("/Users/ada/x @~/secret.txt".to_owned())]);
    let expected = prompt(3, "file:///Users/ada/x %40~/secret.txt");
    assert_eq!(talk.take_lines()?, [expected]);
    Ok(())
}
