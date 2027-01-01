//! What a conversation shows for each kind of event.

use std::path::PathBuf;

use evomix_protocol::{Attachment, AttachmentKind, Content, Event, ToolStatus, Transcript};

use crate::support::{
    BLOCKED, WAITING, answer, blocked, ended, failed, finished, has_ended, message, message_with,
    numbered, problem, rows, said, said_with, started, text, tool,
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
        blocked(1, 1, "x"),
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
    assert_eq!(
        shown,
        [said("a", WAITING), answer("12"), said("b", WAITING)]
    );
}

#[test]
fn a_message_shows_what_was_attached() {
    let design = Attachment {
        id: "7c9f".to_owned(),
        kind: AttachmentKind::Folder,
        name: "design".to_owned(),
        path: Some("/work/design".to_owned()),
        size: None,
        modified: None,
        copy: None,
    };
    let shown = rows(&[message_with("", vec![design.clone()]), message("a")]);
    assert_eq!(
        shown,
        [said_with("", vec![design], WAITING), said("a", WAITING)]
    );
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
        assert_eq!(rows(&events), [said("a", WAITING), stopped, row]);
    }
}

#[test]
fn an_agent_that_only_waited_is_not_missed() {
    for event in [Event::Stopped, Event::Interrupted] {
        let shown = rows(&[message("a"), text("1"), Event::Waiting, event.clone()]);
        assert_eq!(shown, [said("a", WAITING), answer("1")]);

        // The second one ends an agent that nobody has asked anything.
        let shown = rows(&[message("a"), Event::Stopped, event]);
        assert_eq!(shown, [said("a", WAITING), Content::Stopped]);
    }
    let shown = rows(&[message("a"), Event::Waiting, ended()]);
    assert_eq!(shown, [said("a", WAITING), has_ended()]);
}

#[test]
fn an_agent_is_at_work_from_its_first_sign_on() {
    for work in [message("b"), text("1"), started("t", "ls")] {
        let shown = rows(&[Event::Waiting, work.clone(), Event::Stopped]);
        assert_eq!(shown.last(), Some(&Content::Stopped), "{work:?}");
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
    assert_eq!(shown, [problem("x"), said("a", WAITING), problem("x")]);

    let hooks = [blocked(1, 1, "x"), blocked(2, 2, "x")];
    let shown = rows(&[&[message("a"), message("b")][..], &hooks].concat());
    let expected = [said("a", BLOCKED), said("b", BLOCKED), problem("x")];
    assert_eq!(shown, expected);
}

#[test]
fn no_message_up_to_a_taken_one_waits() {
    let events = [message("a"), message("b"), message("c")];
    let taken = Event::Taken { through: 2 };
    let expected = [said("a", None), said("b", None), said("c", WAITING)];
    assert_eq!(rows(&[&events[..], &[taken]].concat()), expected);
}

#[test]
fn every_message_that_a_hook_has_blocked_is_marked() {
    let messages = ["a", "b", "c", "d"].map(message);
    // An agent that starts fresh gets "a" and "c" together, because it never gets "b" again.
    let twice = vec![blocked(2, 2, "x"), blocked(1, 3, "x")];
    for (hooks, marks) in [
        (vec![blocked(2, 2, "x")], [None, BLOCKED, WAITING, WAITING]),
        (vec![blocked(2, 3, "x")], [None, BLOCKED, BLOCKED, WAITING]),
        (twice, [BLOCKED, BLOCKED, BLOCKED, WAITING]),
    ] {
        let shown = rows(&[&messages[..], &hooks].concat());

        let marked = ["a", "b", "c", "d"].iter().zip(marks);
        let mut expected: Vec<_> = marked.map(|(text, mark)| said(text, mark)).collect();
        expected.push(problem("x"));
        assert_eq!(shown, expected);
    }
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
