use super::*;
use crate::{EditKind, Place, Right};

#[test]
fn a_line_says_what_an_agent_wants_to_do() {
    let command = Action::Command {
        command: owned("\n  npm test \nexit"),
        folder: owned("/a"),
        shell: None,
        rights: Vec::new(),
    };
    let input = Action::Input {
        text: owned("yes\nno"),
        program: owned("npm init"),
    };
    let connect = Action::Connect {
        host: owned("a.b"),
        protocol: owned("https"),
    };
    let rights = vec![
        Right::Read(Place::Path(owned("/a"))),
        Right::Write(Place::Temporary),
        Right::Closed(Place::Pattern(owned("*.env"))),
        Right::Network,
    ];
    let plan = Action::Plan {
        text: owned("# Move\n1. Go"),
        file: None,
    };
    let fetch = Action::Fetch {
        address: owned("https://a.b"),
    };
    for (action, topic, summary) in [
        (command, Topic::Command, "npm test"),
        (input, Topic::Input, "yes"),
        (Action::Read(owned("/a")), Topic::Read, "/a"),
        (fetch, Topic::Fetch, "https://a.b"),
        (connect, Topic::Connect, "a.b"),
        (Action::Rights(rights), Topic::Rights, "/a, *.env"),
        (Action::Rights(vec![Right::Network]), Topic::Rights, ""),
        (plan, Topic::Plan, "# Move"),
    ] {
        let (line, _) = asked(approval(action));
        let expected = RequestLine {
            number: 7,
            topic,
            summary: owned(summary),
            count: 1,
            subagent: Some(owned("Explore")),
            server: None,
            outcome: None,
        };
        assert_eq!(line, expected);
    }
}

#[test]
fn a_line_names_the_files_that_would_change() {
    let moved = || EditKind::Move {
        to: owned("/c"),
        leads_to: None,
    };
    for (edits, topic, summary) in [
        (vec![("/a", EditKind::Create)], Topic::Create, "/a"),
        (vec![("/a", EditKind::Change)], Topic::Change, "/a"),
        (vec![("/a", EditKind::Replace)], Topic::Change, "/a"),
        (vec![("/a", EditKind::Delete)], Topic::Delete, "/a"),
        (vec![("/a", moved())], Topic::Move, "/a"),
        (
            vec![("/a", EditKind::Create), ("/b", EditKind::Delete)],
            Topic::Change,
            "/a, /b",
        ),
    ] {
        let (line, _) = asked(files(&edits));
        assert_eq!(
            (line.topic, line.summary.as_str(), line.count),
            (topic, summary, edits.len())
        );
    }
}

#[test]
fn a_line_names_the_server_that_asks_or_has_the_tool() {
    let server = Some(owned("github"));
    let tool = Action::Tool {
        server: server.clone(),
        name: owned("create_issue"),
        about: Some(owned("Creates one")),
        input: Vec::new(),
    };
    let page = About::Page {
        server: owned("github"),
        message: owned("Sign in"),
        address: owned("https://a.b"),
    };
    let form = About::Questions {
        server: server.clone(),
        message: Some(owned("Before I begin")),
        questions: Vec::new(),
    };
    for (about, topic, summary, count) in [
        (approval(tool), Topic::Tool, "create_issue", 1),
        (page, Topic::Page, "https://a.b", 1),
        // Nobody asks anything in it, so the message is all that it says.
        (form, Topic::Questions, "Before I begin", 0),
    ] {
        let (line, _) = asked(about);
        assert_eq!(
            (line.topic, line.summary.as_str(), line.count),
            (topic, summary, count)
        );
        assert_eq!(line.server, server);
    }
}

#[test]
fn a_line_has_the_first_of_the_questions() {
    let (line, _) = asked(questions(&["Why?", "How?", "When?"]));
    assert_eq!(
        (line.topic, line.summary.as_str(), line.count),
        (Topic::Questions, "Why?", 3)
    );

    let (line, _) = asked(questions(&["é".repeat(5_000).as_str()]));
    assert_eq!(line.summary, "é".repeat(200));

    let (line, _) = asked(About::Terminal);
    assert_eq!((line.topic, line.summary.as_str()), (Topic::Terminal, ""));
}
