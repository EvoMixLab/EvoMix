//! A conversation that is read from its end, in parts, and then followed.

use std::iter;

use evomix_protocol::{Content, Event, News, Row, ToolStatus, Transcript};

use crate::support::{
    BLOCKED, WAITING, answer, blocked, ended, failed, finished, has_ended, message, numbered,
    problem, rows, said, started, text, tool,
};

/// What a conversation shows when each part begins at one of these events. The first one comes last.
pub fn in_parts(events: &[Event], beginnings: &[usize]) -> Vec<Content> {
    let mut transcript = Transcript::default();
    let mut shown = Vec::new();
    let mut end = events.len();
    for beginning in beginnings {
        let part = numbered(*beginning as u64, &events[beginning - 1..end]);
        let mut rows = transcript.earlier(part);
        rows.append(&mut shown);
        shown = rows;
        end = beginning - 1;
    }
    shown.into_iter().map(|row| row.content).collect()
}

#[test]
fn an_answer_is_not_shown_before_its_beginning_is_known() {
    let pieces = iter::repeat_n(text("x"), 2_500);
    let events: Vec<Event> = iter::once(message("a")).chain(pieces).collect();
    let shown = [said("a", WAITING), answer(&"x".repeat(2_500))];
    assert_eq!(in_parts(&events, &[1_502, 502]), []);
    assert_eq!(in_parts(&events, &[1_502, 502, 1]), shown);
}

#[test]
fn a_part_begins_where_no_answer_can_go_on() {
    let usage = Event::Usage {
        input_tokens: 12,
        output_tokens: 3,
    };
    let cases = [
        (vec![text("1"), text("2")], 0),
        (vec![text("1"), message("a")], 0),
        (vec![text("1"), message("a"), usage.clone(), text("2")], 0),
        (vec![usage, message("a")], 0),
        (vec![Event::Waiting], 0),
        (vec![finished("t", false), failed("x")], 0),
        (vec![failed("x"), text(""), failed("x")], 0),
        (vec![text("1"), message("a"), text(""), Event::Waiting], 1),
        (vec![text("1"), message("a"), Event::Waiting], 1),
        (vec![text("1"), message("a"), started("t", "ls")], 2),
        (vec![text("1"), Event::Waiting, text("2")], 1),
        (vec![text("1"), failed("x"), message("a"), text("2")], 2),
        (vec![finished("t", false), started("t", "ls"), text("1")], 2),
    ];
    for (events, count) in cases {
        let shown = Transcript::default().earlier(numbered(7, &events));
        assert_eq!(shown.len(), count, "{events:?}");
    }
    // Nothing comes before the first event of a session.
    assert_eq!(rows(&[text("1"), message("a")]).len(), 2);
}

#[test]
fn results_find_their_calls_in_earlier_parts() {
    let events = [
        message("a"),
        started("t", "a"),
        started("t", "b"),
        started("u", "c"),
        finished("t", false),
        started("v", "d"),
        finished("t", true),
    ];
    let expected = [
        said("a", WAITING),
        tool("a", ToolStatus::Failed, Some(7)),
        tool("b", ToolStatus::Done, Some(5)),
        tool("c", ToolStatus::Running, None),
        tool("d", ToolStatus::Running, None),
    ];
    assert_eq!(in_parts(&events, &[6, 4, 1]), expected);
    assert_eq!(rows(&events), expected);
}

#[test]
fn results_do_not_go_past_the_end_of_an_agent() {
    let events = [
        started("t", "a"),
        started("u", "b"),
        started("v", "c"),
        finished("t", false),
        ended(),
        started("w", "d"),
        finished("u", false),
        finished("v", false),
    ];
    let expected = [
        tool("a", ToolStatus::Done, Some(4)),
        tool("b", ToolStatus::Stopped, None),
        tool("c", ToolStatus::Stopped, None),
        has_ended(),
        tool("d", ToolStatus::Running, None),
    ];
    for beginnings in [&[1][..], &[6, 1], &[6, 3, 1], &[6, 3, 2, 1]] {
        assert_eq!(in_parts(&events, beginnings), expected, "{beginnings:?}");
    }
}

#[test]
fn a_result_after_the_end_of_its_agent_comes_too_late() {
    let call = [message("a"), started("t", "a")];
    let end = [started("u", "b"), Event::Stopped, finished("t", false)];
    let expected = [
        said("a", WAITING),
        tool("a", ToolStatus::Stopped, None),
        tool("b", ToolStatus::Stopped, None),
        Content::Stopped,
    ];
    assert_eq!(in_parts(&[&call[..], &end].concat(), &[3, 1]), expected);

    let expected = News {
        tools: vec![(2, ToolStatus::Stopped, None)],
        rows: vec![row(3, Content::Stopped)],
        ..News::default()
    };
    assert_eq!(news(&call, &end[1..]), expected);
}

#[test]
fn messages_in_earlier_parts_are_taken_too() {
    let taken = Event::Taken { through: 2 };
    let events = [message("a"), message("b"), started("t", "ls"), taken];
    let call = tool("ls", ToolStatus::Running, None);
    let expected = [said("a", None), said("b", None), call];
    assert_eq!(in_parts(&events, &[3, 1]), expected);
}

#[test]
fn messages_in_earlier_parts_are_blocked_too() {
    let texts = ["a", "b", "c", "d"].map(message);
    let hooks = [failed("y"), blocked(2, 3, "x")];
    let expected = [
        said("a", None),
        said("b", BLOCKED),
        said("c", BLOCKED),
        said("d", WAITING),
        problem("y"),
        problem("x"),
    ];
    let events = [&texts[..], &hooks].concat();
    for beginnings in [&[1][..], &[5, 1], &[5, 3, 1]] {
        assert_eq!(in_parts(&events, beginnings), expected, "{beginnings:?}");
    }
}

fn row(number: u64, content: Content) -> Row {
    Row { number, content }
}

/// What the later events change, after the others have been read at once.
pub fn news(known: &[Event], later: &[Event]) -> News {
    let mut transcript = Transcript::default();
    transcript.earlier(numbered(1, known));
    transcript.later(numbered(known.len() as u64 + 1, later))
}

#[test]
fn news_go_on_with_the_last_answer() {
    let later = [
        text("2"),
        message("b"),
        text("3"),
        Event::Waiting,
        text("4"),
    ];
    let expected = News {
        text: "23".to_owned(),
        rows: vec![row(4, said("b", WAITING)), row(7, answer("4"))],
        ..News::default()
    };
    assert_eq!(news(&[message("a"), text("1")], &later), expected);
}

#[test]
fn news_finish_what_was_shown_as_running() {
    let known = [message("a"), started("t", "a"), started("u", "b")];
    let new_call = [started("v", "c"), finished("v", true)];
    let later = [
        &[Event::Taken { through: 1 }, finished("u", false)],
        &new_call[..],
    ]
    .concat();
    let expected = News {
        taken: Some(1),
        tools: vec![(3, ToolStatus::Done, Some(5))],
        rows: vec![row(6, tool("c", ToolStatus::Failed, Some(7)))],
        ..News::default()
    };
    assert_eq!(news(&known, &later), expected);

    let expected = News {
        tools: vec![
            (2, ToolStatus::Stopped, None),
            (3, ToolStatus::Stopped, None),
        ],
        rows: vec![row(4, Content::Stopped)],
        ..News::default()
    };
    assert_eq!(news(&known, &[Event::Stopped]), expected);
}

#[test]
fn news_finish_the_latest_call_first() {
    let calls = [started("t", "a"), started("t", "b"), started("t", "c")];
    let mut transcript = Transcript::default();
    transcript.earlier(numbered(3, &calls[2..]));
    transcript.earlier(numbered(1, &calls[..2]));

    let news = transcript.later(numbered(4, &[finished("t", false), finished("t", false)]));

    let expected = [
        (3, ToolStatus::Done, Some(4)),
        (2, ToolStatus::Done, Some(5)),
    ];
    assert_eq!(news.tools, expected);
}

#[test]
fn news_with_a_message_that_is_taken_at_once() {
    let expected = News {
        taken: Some(2),
        rows: vec![row(2, said("b", None))],
        ..News::default()
    };
    let later = [message("b"), Event::Taken { through: 2 }];
    assert_eq!(news(&[message("a")], &later), expected);
}

#[test]
fn news_name_the_messages_that_a_hook_has_blocked() {
    let known = [message("a"), message("b"), message("c")];
    let later = [blocked(2, 2, "x"), message("d"), blocked(3, 5, "y")];
    let expected = News {
        taken: Some(5),
        blocked: vec![(2, 2), (3, 5)],
        rows: vec![
            row(4, problem("x")),
            row(5, said("d", BLOCKED)),
            row(6, problem("y")),
        ],
        ..News::default()
    };
    assert_eq!(news(&known, &later), expected);
}

#[test]
fn news_know_what_was_shown_last() {
    let known = [message("a"), failed("x"), Event::Waiting];
    assert_eq!(
        news(&known, &[failed("x"), Event::Stopped]),
        News::default()
    );
}

#[test]
fn an_answer_stays_whole_when_it_is_followed_before_it_is_shown() {
    let mut transcript = Transcript::default();
    for number in [2, 3] {
        let news = transcript.later(numbered(number, &[text("x")]));
        assert_eq!(news, News::default());
    }

    let shown = transcript.earlier(numbered(1, &[message("a")]));

    assert_eq!(shown, [row(1, said("a", WAITING)), row(2, answer("xx"))]);
}

#[test]
fn a_session_can_be_followed_before_anything_is_shown() {
    let mut transcript = Transcript::default();
    let news = transcript.later(numbered(3, &[text("2"), text("3")]));
    assert_eq!(news, News::default());

    let news = transcript.later(numbered(5, &[Event::Waiting, message("b")]));
    assert_eq!(news.rows, [row(6, said("b", WAITING))]);

    let shown = transcript.earlier(numbered(1, &[message("a"), text("1")]));
    assert_eq!(shown, [row(1, said("a", WAITING)), row(2, answer("123"))]);
}
