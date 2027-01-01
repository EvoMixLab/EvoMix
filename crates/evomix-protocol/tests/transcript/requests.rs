//! What a conversation shows of requests and their answers.

use evomix_protocol::{Content, Event, ToolStatus};

use crate::support::{
    ALLOWED, Asker, NOT_ANSWERED, REFUSED, WAITING, WITHDRAWN, allowed, answer, asked, asking_tool,
    ended, finished, has_ended, line, message, refused, rows, said, started, text, tool, withdrawn,
};

#[test]
fn a_request_stands_at_its_tool_call() {
    let mut events = vec![started("t", "ls"), asked("r", Some("t"), Asker::Agent)];
    let waits = asking_tool("ls", ToolStatus::Waiting, None, &[line(2, None)]);
    assert_eq!(rows(&events), [waits]);

    events.push(allowed("r"));
    let goes_on = asking_tool("ls", ToolStatus::Running, None, &[line(2, ALLOWED)]);
    assert_eq!(rows(&events), [goes_on]);

    events.push(finished("t", false));
    let done = asking_tool("ls", ToolStatus::Done, Some(4), &[line(2, ALLOWED)]);
    assert_eq!(rows(&events), [done]);
}

#[test]
fn a_request_without_a_tool_call_is_a_row() {
    for (end, outcome) in [
        (vec![], None),
        (vec![allowed("r")], ALLOWED),
        (vec![refused("r")], REFUSED),
        (vec![withdrawn("r")], WITHDRAWN),
    ] {
        let events = [vec![message("a"), asked("r", None, Asker::Agent)], end].concat();
        let expected = [said("a", WAITING), Content::Request(line(2, outcome))];
        assert_eq!(rows(&events), expected);
    }
}

#[test]
fn a_request_for_an_unknown_tool_call_shows_nowhere() {
    let request = asked("r", Some("x"), Asker::Agent);
    assert_eq!(rows(&[message("a"), request]), [said("a", WAITING)]);
}

#[test]
fn a_tool_call_waits_while_one_of_its_requests_is_open() {
    let ask = |id| asked(id, Some("t"), Asker::Agent);
    let events = [started("t", "ls"), ask("r"), ask("s"), allowed("r")];
    let lines = [line(2, ALLOWED), line(3, None)];
    let waits = asking_tool("ls", ToolStatus::Waiting, None, &lines);
    assert_eq!(rows(&events), [waits]);
}

#[test]
fn a_refused_tool_call_is_refused_unless_it_succeeds_all_the_same() {
    for (result, status, output) in [
        (vec![], ToolStatus::Refused, None),
        (vec![finished("t", true)], ToolStatus::Refused, Some(4)),
        // Only one step of a command was refused.
        (vec![finished("t", false)], ToolStatus::Done, Some(4)),
    ] {
        let ask = asked("r", Some("t"), Asker::Agent);
        let events = [vec![started("t", "ls"), ask, refused("r")], result].concat();
        let expected = asking_tool("ls", status, output, &[line(2, REFUSED)]);
        assert_eq!(rows(&events), [expected]);
    }
}

#[test]
fn a_tool_call_stays_refused_when_another_of_its_requests_is_allowed() {
    let ask = |id| asked(id, Some("t"), Asker::Agent);
    let answers = [refused("r"), allowed("s")];
    let events = [&[started("t", "ls"), ask("r"), ask("s")][..], &answers].concat();
    let lines = [line(2, REFUSED), line(3, ALLOWED)];
    let expected = asking_tool("ls", ToolStatus::Refused, None, &lines);
    assert_eq!(rows(&events), [expected]);
}

#[test]
fn a_tool_call_whose_request_is_not_needed_any_more_goes_on() {
    let ask = asked("r", Some("t"), Asker::Agent);
    let shown = rows(&[started("t", "ls"), ask, withdrawn("r")]);
    let expected = asking_tool("ls", ToolStatus::Running, None, &[line(2, WITHDRAWN)]);
    assert_eq!(shown, [expected]);
}

#[test]
fn what_is_open_when_its_agent_goes_was_not_answered() {
    for (end, row) in [
        (Event::Stopped, Content::Stopped),
        (Event::Interrupted, Content::Interrupted),
        (ended(), has_ended()),
    ] {
        let events = [
            started("t", "a"),
            started("u", "b"),
            asked("r", Some("t"), Asker::Agent),
            asked("s", Some("u"), Asker::Agent),
            asked("q", None, Asker::Agent),
            refused("s"),
            end,
            // Too late, for example from an agent that goes on with the session.
            allowed("q"),
        ];
        let expected = [
            asking_tool("a", ToolStatus::Stopped, None, &[line(3, NOT_ANSWERED)]),
            asking_tool("b", ToolStatus::Refused, None, &[line(4, REFUSED)]),
            Content::Request(line(5, NOT_ANSWERED)),
            row,
        ];
        assert_eq!(rows(&events), expected);
    }
}

#[test]
fn an_identifier_can_come_again() {
    let ask = || asked("r", None, Asker::Agent);
    let shown = rows(&[ask(), allowed("r"), ask(), refused("r"), allowed("r")]);
    let expected = [line(1, ALLOWED), line(3, REFUSED)].map(Content::Request);
    assert_eq!(shown, expected);
}

#[test]
fn only_a_row_of_the_agent_itself_ends_an_answer() {
    for (asker, call, answers) in [
        (Asker::Agent, None, &["1", "2"][..]),
        (Asker::Agent, Some("t"), &["12"]),
        (Asker::Subagent, None, &["12"]),
        (Asker::Server, None, &["12"]),
        (Asker::Server, Some("t"), &["12"]),
        (Asker::Form, None, &["12"]),
        (Asker::Form, Some("t"), &["12"]),
        (Asker::McpTool, None, &["12"]),
        (Asker::McpTool, Some("t"), &["12"]),
    ] {
        let events = [
            started("t", "ls"),
            text("1"),
            asked("r", call, asker),
            text("2"),
        ];
        let shown = rows(&events).into_iter();
        let shown: Vec<_> = shown
            .filter(|content| matches!(content, Content::Answer(_)))
            .collect();
        let expected: Vec<_> = answers.iter().map(|text| answer(text)).collect();
        assert_eq!(shown, expected, "{asker:?} at {call:?}");
    }
    for end in [allowed("r"), refused("r"), withdrawn("r")] {
        let ask = asked("r", None, Asker::Agent);
        let shown = rows(&[ask, text("1"), end, text("2")]);
        assert_eq!(shown.last(), Some(&answer("12")));
    }
}

#[test]
fn a_request_does_not_say_that_the_agent_is_at_work() {
    let ask = asked("r", None, Asker::Subagent);
    let shown = rows(&[message("a"), Event::Waiting, ask, Event::Stopped]);
    let request = Content::Request(evomix_protocol::RequestLine {
        subagent: Some("Explore".to_owned()),
        ..line(3, NOT_ANSWERED)
    });
    assert_eq!(shown, [said("a", WAITING), request]);
    assert_eq!(
        rows(&[started("t", "ls")]),
        [tool("ls", ToolStatus::Running, None)]
    );
}

#[test]
fn a_request_about_a_finished_call_stands_at_its_row() {
    let mut events = vec![
        started("t", "ls"),
        finished("t", false),
        asked("r", Some("t"), Asker::Agent),
    ];
    let waits = asking_tool("ls", ToolStatus::Waiting, Some(2), &[line(3, None)]);
    assert_eq!(rows(&events), [waits]);

    events.push(allowed("r"));
    let done = asking_tool("ls", ToolStatus::Done, Some(2), &[line(3, ALLOWED)]);
    assert_eq!(rows(&events), [done]);
}

#[test]
fn a_call_that_finishes_while_its_request_is_open_waits_for_the_answer() {
    let mut events = vec![
        started("t", "ls"),
        asked("r", Some("t"), Asker::Agent),
        finished("t", false),
    ];
    let waits = asking_tool("ls", ToolStatus::Waiting, Some(3), &[line(2, None)]);
    assert_eq!(rows(&events), [waits]);

    events.push(allowed("r"));
    let done = asking_tool("ls", ToolStatus::Done, Some(3), &[line(2, ALLOWED)]);
    assert_eq!(rows(&events), [done]);
}

#[test]
fn a_finished_call_is_judged_by_its_requests_as_a_running_one_is() {
    for (failed, answer, status, outcome) in [
        (true, refused("r"), ToolStatus::Refused, REFUSED),
        (false, refused("r"), ToolStatus::Done, REFUSED),
        (true, allowed("r"), ToolStatus::Failed, ALLOWED),
    ] {
        let events = [
            started("t", "ls"),
            finished("t", failed),
            asked("r", Some("t"), Asker::Agent),
            answer,
        ];
        let expected = asking_tool("ls", status, Some(2), &[line(3, outcome)]);
        assert_eq!(rows(&events), [expected]);
    }
}

#[test]
fn a_call_that_is_over_keeps_its_status_when_its_agent_goes() {
    let events = [
        started("t", "ls"),
        finished("t", false),
        asked("r", Some("t"), Asker::Agent),
        Event::Stopped,
    ];
    let expected = [
        asking_tool("ls", ToolStatus::Done, Some(2), &[line(3, NOT_ANSWERED)]),
        Content::Stopped,
    ];
    assert_eq!(rows(&events), expected);
}
