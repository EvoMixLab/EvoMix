//! The errors that Claude Code answers a prompt with: what the person reads, and whether the session
//! starts again.

use evomix_host::Event;
use serde_json::json;

use crate::TestResult;
use crate::talk::{failed, ready};

/// The code, the kind, the detail, what the person reads, and whether the session starts again for
/// this kind, whatever became of the message.
const ROWS: [(i64, &str, &str, &str, bool); 11] = [
    (
        -32000,
        "authentication_failed",
        "Not signed in",
        "Claude Code could not sign in.\n\
         Run \"claude\" in a terminal and sign in. Then send the message again.\nNot signed in",
        true,
    ),
    (
        -31001,
        "rate_limit",
        "API Error: Rate limit reached",
        "Claude Code has reached its usage limit.\n\
         Wait until the limit is reset, and then send the message again.\n\
         API Error: Rate limit reached",
        false,
    ),
    (
        -31000,
        "server_error",
        "API Error: 500",
        "Claude Code could not answer the message.\nSend the message again.\nAPI Error: 500",
        false,
    ),
    (
        -31000,
        "agent_ended",
        "Exit status 1",
        "Claude Code has ended.\nSend a message to start it again.\nExit status 1",
        true,
    ),
    (
        -32603,
        "hook_fault",
        "Stop",
        "EvoMix has missed an event of Claude Code.\n\
         Send a message to start Claude Code again. The conversation is complete.\nStop",
        true,
    ),
    (
        -31000,
        "message_not_accepted",
        "EvoMix has waited 30 seconds",
        "Claude Code did not accept the message.\nSend the message again.\n\
         EvoMix has waited 30 seconds",
        true,
    ),
    (
        -31000,
        "message_unconfirmed",
        "A line of the transcript could not be read",
        "EvoMix cannot tell whether Claude Code has the message.\n\
         Ask Claude Code about it before you send it again.\n\
         A line of the transcript could not be read",
        true,
    ),
    (
        -31000,
        "hooks_unreachable",
        "No hook has come within 10 seconds",
        "EvoMix gets no events from Claude Code.\n\
         Add \"http://127.0.0.1:*\" to \"allowedHttpHookUrls\" in the settings of Claude Code. \
         Do not send the message again, because Claude Code has it.\n\
         No hook has come within 10 seconds",
        true,
    ),
    (
        -31000,
        "not_saved",
        "The transcript should be at /home/ada/session.jsonl",
        "Claude Code cannot save the conversation.\n\
         Check that the disk has free space and that Claude Code may write to the folder.\n\
         The transcript should be at /home/ada/session.jsonl",
        false,
    ),
    (
        -32002,
        "agent_ended",
        "Exit status 1",
        "Claude Code has ended.\nSend a message to start it again.\nExit status 1",
        true,
    ),
    (
        -31000,
        "transcript_unreadable",
        "Read error",
        "Claude Code cannot read its conversation.\n\
         Send a message to start Claude Code again.\nRead error",
        true,
    ),
];

#[test]
fn each_error_of_a_turn_says_what_happened_and_whether_the_session_starts_again() -> TestResult {
    for (code, kind, detail, reason, restarts) in ROWS {
        for taken_before in [true, false] {
            let mut talk = ready()?;
            talk.send("hello");
            talk.take_lines()?;
            if taken_before {
                talk.taken();
                talk.take_events();
            }
            let data = json!({"kind": kind, "detail": detail});
            talk.fail(3, json!({"code": code, "message": kind, "data": data}));
            assert_eq!(
                talk.take_events(),
                [failed(reason), Event::Waiting],
                "{kind}"
            );
            assert_eq!(talk.start_again, restarts || !taken_before, "{kind}");
        }
    }
    Ok(())
}

#[test]
fn an_error_of_a_kind_that_the_app_does_not_know_shows_the_message_and_the_detail() -> TestResult {
    let mut talk = ready()?;
    talk.send("hello");
    talk.take_lines()?;
    talk.taken();
    talk.take_events();
    let data = json!({"kind": "something_new", "detail": "It is full"});
    talk.fail(
        3,
        json!({"code": -31000, "message": "Make room first.", "data": data}),
    );
    let reason = "Claude Code could not answer the message.\nSend the message again.\n\
        Make room first.\nIt is full";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    Ok(())
}

#[test]
fn a_missed_event_without_a_detail_leaves_the_detail_out_and_not_the_message_of_the_server()
-> TestResult {
    let mut talk = ready()?;
    talk.send("hello");
    talk.take_lines()?;
    let error = json!({"code": -32603, "message": "the words of the server", "data": {"kind": "hook_fault"}});
    talk.fail(3, error);
    let reason = "EvoMix has missed an event of Claude Code.\n\
        Send a message to start Claude Code again. The conversation is complete.";
    assert_eq!(talk.take_events(), [failed(reason), Event::Waiting]);
    Ok(())
}
