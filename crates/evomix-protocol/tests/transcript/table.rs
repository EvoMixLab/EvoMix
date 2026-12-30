//! What a conversation shows for each kind of event.

use std::path::PathBuf;

use evomix_protocol::{Content, Event, ToolStatus, Transcript};

use crate::support::{
    answer, ended, failed, finished, has_ended, message, numbered, problem, rows, said, started,
    text, tool,
};

#[test]
fn an_answer_goes_on_after_some_events_and_ends_with_others() {
    let ready = Event::Ready {
        session: "s1".to_owned(),
    };
    let changed = Event::FileChanged {
        path: PathBuf::from("/work/notes"),
    };
    let usage = Event::Usage {
        input_tokens: 12,
        output_tokens: 3,
    };
    for between in [ready, changed, usage, finished("t", false), message("b")] {
        let shown = rows(&[text("1"), between.clone(), text("2")]);
        assert_eq!(shown[0], answer("12"), "{between:?}");
    }
    let ends = [Event::Waiting, Event::Stopped, Event::Interrupted, ended()];
    let others = [
        started("t", "ls"),
        failed("x"),
        blocked(1, "x"),
        Event::Taken { through: 1 },
    ];
    for between in ends.into_iter().chain(others) {
        let shown = rows(&[text("1"), between.clone(), text("2")]);
        assert_eq!(shown.first(), Some(&answer("1")), "{between:?}");
        assert_eq!(shown.last(), Some(&answer("2")), "{between:?}");
    }
}

#[test]
fn a_message_in_between_stands_below_the_whole_answer() {
    let shown = rows(&[message("a"), text("1"), message("b"), text("2")]);
    assert_eq!(shown, [said("a", false), answer("12"), said("b", false)]);
}

#[test]
fn an_empty_text_begins_no_answer() {
    let events = [message("a"), text(""), text(""), text("1"), text("")];
    let shown = Transcript::default().earlier(numbered(1, &events));
    let answers = shown.iter().filter(|row| row.content == answer("1"));
    assert_eq!(answers.map(|row| row.number).collect::<Vec<_>>(), [4]);
    assert_eq!(shown.len(), 2);

    // An agent that sends one is at work all the same.
    let shown = rows(&[Event::Waiting, text(""), Event::Stopped]);
    assert_eq!(shown, [Content::Stopped]);
}

#[test]
fn a_row_has_the_number_of_its_first_event() {
    let events = [
        message("a"),
        text("1"),
        text("2"),
        Event::Waiting,
        text("3"),
    ];
    let shown = Transcript::default().earlier(numbered(1, &events));
    let numbers: Vec<u64> = shown.iter().map(|row| row.number).collect();
    assert_eq!(numbers, [1, 2, 5]);
}

#[test]
fn a_result_belongs_to_the_latest_call_without_one() {
    let calls = [started("t", "a"), started("t", "b"), started("u", "c")];
    let results = [finished("t", false), finished("t", true)];
    let shown = rows(&[&calls[..], &results[..]].concat());
    let expected = [
        tool("a", ToolStatus::Failed, Some(5)),
        tool("b", ToolStatus::Done, Some(4)),
        tool("c", ToolStatus::Running, None),
    ];
    assert_eq!(shown, expected);
}

#[test]
fn what_still_runs_when_its_agent_goes_is_stopped() {
    let ends = [
        (Event::Stopped, Content::Stopped),
        (Event::Interrupted, Content::Interrupted),
        (ended(), has_ended()),
    ];
    for (event, row) in ends {
        // The result comes too late, for example from an agent that goes on with the session.
        let events = [
            message("a"),
            started("t", "ls"),
            event,
            finished("t", false),
        ];
        let stopped = tool("ls", ToolStatus::Stopped, None);
        assert_eq!(rows(&events), [said("a", false), stopped, row]);
    }
}

#[test]
fn an_agent_that_only_waited_is_not_missed() {
    for event in [Event::Stopped, Event::Interrupted] {
        let shown = rows(&[message("a"), text("1"), Event::Waiting, event.clone()]);
        assert_eq!(shown, [said("a", false), answer("1")]);

        // The second one ends an agent that nobody has asked anything.
        let shown = rows(&[message("a"), Event::Stopped, event]);
        assert_eq!(shown, [said("a", false), Content::Stopped]);
    }
    let shown = rows(&[message("a"), Event::Waiting, ended()]);
    assert_eq!(shown, [said("a", false), has_ended()]);
}

#[test]
fn an_agent_is_at_work_from_its_first_sign_on() {
    for work in [message("b"), text("1"), started("t", "ls")] {
        let shown = rows(&[Event::Waiting, work.clone(), Event::Stopped]);
        assert_eq!(shown.last(), Some(&Content::Stopped), "{work:?}");
    }
}

fn blocked(through: u64, reason: &str) -> Event {
    Event::Blocked {
        first: through,
        through,
        reason: reason.to_owned(),
    }
}

#[test]
fn the_same_problem_twice_in_a_row_is_one_row() {
    let events = [
        failed("x"),
        Event::Waiting,
        failed("x"),
        failed("y"),
        failed("x"),
    ];
    assert_eq!(rows(&events), [problem("x"), problem("y"), problem("x")]);

    let shown = rows(&[failed("x"), message("a"), failed("x")]);
    assert_eq!(shown, [problem("x"), said("a", false), problem("x")]);

    let twice = [message("a"), message("b"), blocked(1, "x"), blocked(2, "x")];
    assert_eq!(
        rows(&twice),
        [said("a", true), said("b", true), problem("x")]
    );
}

#[test]
fn no_message_up_to_a_taken_or_blocked_one_waits() {
    let messages = [message("a"), message("b"), message("c")];
    let expected = [said("a", true), said("b", true), said("c", false)];

    let taken = Event::Taken { through: 2 };
    assert_eq!(rows(&[&messages[..], &[taken]].concat()), expected);

    let shown = rows(&[&messages[..], &[blocked(2, "x")]].concat());
    assert_eq!(shown, [&expected[..], &[problem("x")]].concat());
}

/// The line that a conversation shows for a tool with this input.
fn summary(input: &str) -> String {
    match rows(&[started("t", input)]).pop() {
        Some(Content::Tool { summary, .. }) => summary,
        other => format!("not a tool: {other:?}"),
    }
}

#[test]
fn a_tool_is_described_in_one_line() {
    assert_eq!(summary("cargo test\ncargo fmt"), "cargo test");
    assert_eq!(summary("\n  \n  cargo test  \n"), "cargo test");
    assert_eq!(summary(""), "");
    assert_eq!(summary(&"é".repeat(300)), "é".repeat(200));
}

#[test]
fn a_tool_with_an_object_is_described_by_its_most_telling_text() {
    assert_eq!(
        summary(r#"{"timeout":5,"path":"/b","file_path":"/a"}"#),
        "/a"
    );
    assert_eq!(
        summary(r#"{"command":"\nls\npwd","description":"Lists"}"#),
        "ls"
    );
    assert_eq!(
        summary(r#"{"command":["ls"],"query":" ","url":"a.dev"}"#),
        "a.dev"
    );
    assert_eq!(
        summary("{\n  \"a\": [2],\n  \"b\": 1\n}"),
        r#"{"a":[2],"b":1}"#
    );
    assert_eq!(summary("[\"ls\",\n\"pwd\"]"), "[\"ls\",");
}
