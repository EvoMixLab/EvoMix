//! Requests in a conversation that is read from its end, in parts, and then followed.

use evomix_protocol::{Content, Event, News, Row, ToolStatus, Transcript};

use crate::parts::{in_parts, news};
use crate::support::{
    ALLOWED, Asker, NOT_ANSWERED, REFUSED, WAITING, WITHDRAWN, allowed, asked, asking_tool, ended,
    failed, finished, has_ended, line, message, numbered, refused, rows, said, started, withdrawn,
};

#[test]
fn an_answer_finds_its_request_in_an_earlier_part() {
    let events = [
        message("a"),
        started("t", "a"),
        asked("r", Some("t"), Asker::Agent),
        asked("s", None, Asker::Agent),
        started("u", "b"),
        refused("r"),
        withdrawn("s"),
        finished("t", true),
    ];
    let expected = [
        said("a", WAITING),
        asking_tool("a", ToolStatus::Refused, Some(8), &[line(3, REFUSED)]),
        Content::Request(line(4, WITHDRAWN)),
        asking_tool("b", ToolStatus::Running, None, &[]),
    ];
    for beginnings in [&[1][..], &[5, 1], &[7, 5, 3, 1]] {
        assert_eq!(in_parts(&events, beginnings), expected, "{beginnings:?}");
    }
}

#[test]
fn a_request_finds_its_tool_call_in_an_earlier_part() {
    let events = [
        message("a"),
        started("t", "a"),
        started("u", "b"),
        asked("r", Some("t"), Asker::Agent),
        asked("s", Some("t"), Asker::Agent),
        allowed("r"),
    ];
    let lines = [line(4, ALLOWED), line(5, None)];
    let expected = [
        said("a", WAITING),
        asking_tool("a", ToolStatus::Waiting, None, &lines),
        asking_tool("b", ToolStatus::Running, None, &[]),
    ];
    assert_eq!(in_parts(&events, &[3, 1]), expected);
    assert_eq!(rows(&events), expected);
}

#[test]
fn answers_do_not_go_past_the_end_of_an_agent() {
    let events = [
        started("t", "a"),
        asked("r", Some("t"), Asker::Agent),
        asked("s", None, Asker::Agent),
        ended(),
        started("u", "b"),
        allowed("r"),
        allowed("s"),
    ];
    let expected = [
        asking_tool("a", ToolStatus::Stopped, None, &[line(2, NOT_ANSWERED)]),
        Content::Request(line(3, NOT_ANSWERED)),
        has_ended(),
        asking_tool("b", ToolStatus::Running, None, &[]),
    ];
    for beginnings in [&[1][..], &[5, 1], &[5, 3, 1]] {
        assert_eq!(in_parts(&events, beginnings), expected, "{beginnings:?}");
    }
}

/// It does not say whether the agent was at work, and so whether somebody misses it afterwards.
#[test]
fn a_part_does_not_begin_with_a_request() {
    for asker in [Asker::Agent, Asker::Subagent] {
        let events = [failed("x"), asked("r", None, asker), Event::Stopped];
        let shown = Transcript::default().earlier(numbered(7, &events));
        assert_eq!(shown, [], "{asker:?}");
    }
}

#[test]
fn news_complete_a_line_that_is_shown() {
    let known = [
        message("a"),
        started("t", "a"),
        asked("r", Some("t"), Asker::Agent),
        asked("s", None, Asker::Agent),
    ];
    let later = [
        allowed("r"),
        withdrawn("s"),
        asked("q", Some("t"), Asker::Agent),
        asked("p", None, Asker::Agent),
        allowed("p"),
    ];
    let expected = News {
        tools: vec![
            (2, ToolStatus::Running, None),
            (2, ToolStatus::Waiting, None),
        ],
        requests: vec![
            (2, line(3, ALLOWED)),
            (4, line(4, WITHDRAWN)),
            (2, line(7, None)),
        ],
        rows: vec![Row {
            number: 8,
            content: Content::Request(line(8, ALLOWED)),
        }],
        ..News::default()
    };
    assert_eq!(news(&known, &later), expected);
}
