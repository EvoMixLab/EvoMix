use serde_json::Number;

use super::*;
use crate::{Approval, Choice, EditKind, FileEdit, Limits, Place, Refusals, Right};

fn owned(text: &str) -> String {
    text.to_owned()
}

fn asked(about: About) -> (RequestLine, Asked) {
    let request = Request {
        subagent: Some(owned("Explore")),
        call: None,
        reason: None,
        refusals: Refusals::default(),
        about,
    };
    line(7, request)
}

fn approval(action: Action) -> About {
    About::Approval(Approval {
        action,
        details: Vec::new(),
        grants: Vec::new(),
        only_subagent: false,
    })
}

fn files(edits: &[(&str, EditKind)]) -> About {
    let edits = edits.iter().map(|(path, kind)| FileEdit {
        path: owned(path),
        leads_to: None,
        is_outside: false,
        kind: kind.clone(),
        difference: String::new(),
        not_compared: None,
    });
    approval(Action::Files(edits.collect()))
}

fn questions(texts: &[&str]) -> About {
    let questions = texts
        .iter()
        .map(|text| question(text, Input::YesNo { preset: None }));
    About::Questions {
        server: None,
        message: Some(owned("Before I begin")),
        questions: questions.collect(),
    }
}

fn question(text: &str, input: Input) -> Question {
    Question {
        title: None,
        text: owned(text),
        is_needed: false,
        input,
    }
}

/// A request that offers one permission and the questions given.
fn offer(questions: Vec<Question>) -> Asked {
    Asked {
        grants: vec![Grant::SameFiles],
        only_subagent: false,
        questions,
    }
}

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
    let moved = || EditKind::Move { to: owned("/c") };
    for (edits, topic, summary) in [
        (vec![("/a", EditKind::Create)], Topic::Create, "/a"),
        (vec![("/a", EditKind::Change)], Topic::Change, "/a"),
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

#[test]
fn a_line_says_what_was_allowed_or_refused() {
    let grants = vec![
        Grant::SameFiles,
        Grant::SameTool,
        Grant::Rules(vec![owned("Bash(ls)")]),
    ];
    let offer = || Asked {
        grants: grants.clone(),
        only_subagent: true,
        questions: Vec::new(),
    };
    let allowed = |grants| Outcome::Allowed {
        grants,
        only_subagent: true,
    };
    for (places, expected) in [
        (vec![], vec![]),
        (vec![0, 2], vec![grants[0].clone(), grants[2].clone()]),
    ] {
        let answer = Answer::Allow { grants: places };
        assert_eq!(outcome(offer(), answer), allowed(expected));
    }
    let reason = Some(owned("We use pnpm"));
    let refused = Answer::Refuse {
        reason: reason.clone(),
        goes_on: true,
    };
    assert_eq!(outcome(offer(), refused), Outcome::Refused { reason });
}

#[test]
fn an_empty_reason_is_no_reason() {
    // Like an empty own text, an empty reason would show a colon with nothing after it.
    let refused = Answer::Refuse {
        reason: Some(String::new()),
        goes_on: true,
    };
    assert_eq!(
        outcome(offer(Vec::new()), refused),
        Outcome::Refused { reason: None }
    );
}

#[test]
fn a_line_has_each_question_with_its_answer() {
    let option = |label| Choice {
        label: owned(label),
        about: None,
        preview: None,
    };
    let choice = Input::Choice {
        options: vec![option("One"), option("Two")],
        several: true,
        own_text: true,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let input = || Input::YesNo { preset: None };
    let names = ["a", "b", "c", "d", "e", "f", "g"];
    let mut asked = Asked {
        questions: names.map(|name| question(name, input())).to_vec(),
        ..Asked::default()
    };
    asked.questions[0].input = choice;
    let number = Number::from_f64(2.5).map(Value::Number);
    // There is no answer for the last question.
    let answers = vec![
        Some(Value::Choice {
            places: vec![0, 1],
            own: Some(owned("mine")),
        }),
        Some(Value::Text(owned("x"))),
        number,
        Some(Value::YesNo(true)),
        Some(Value::Hidden),
        None,
    ];

    let Outcome::Replied(replies) = outcome(asked, Answer::Reply(answers)) else {
        panic!("it is no reply");
    };

    let words = |text| Reply::Words(owned(text));
    let expected = [
        words("One, Two, mine"),
        words("x"),
        words("2.5"),
        Reply::YesNo(true),
        Reply::Hidden,
        Reply::Nothing,
        Reply::Nothing,
    ];
    let expected = names.map(owned).into_iter().zip(expected);
    assert_eq!(replies, expected.collect::<Vec<_>>());
}

#[test]
fn an_answer_without_words_is_nothing() {
    let choice = Input::Choice {
        options: Vec::new(),
        several: true,
        own_text: true,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let nothing = Value::Choice {
        places: Vec::new(),
        own: None,
    };
    for value in [nothing, Value::Text(String::new())] {
        assert_eq!(reply(&choice, value), Some(Reply::Nothing));
    }
}

#[test]
fn an_answer_that_does_not_fit_the_request_is_a_misfit() {
    let yes_no = || question("Why?", Input::YesNo { preset: None });
    // A place that the request does not offer would lose the grant beside it without a word.
    let missing_grant = Answer::Allow { grants: vec![0, 7] };
    assert_eq!(outcome(offer(Vec::new()), missing_grant), Outcome::Misfit);
    // A second answer for a question that is not there would be lost without a word.
    let extra = vec![Some(Value::YesNo(true)), Some(Value::YesNo(true))];
    let extra = Answer::Reply(extra);
    assert_eq!(outcome(offer(vec![yes_no()]), extra), Outcome::Misfit);
    // An option that is not there, and a choice for a question that has no options.
    let option = Choice {
        label: owned("One"),
        about: None,
        preview: None,
    };
    let choice = Input::Choice {
        options: vec![option],
        several: true,
        own_text: false,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let picked = |places: Vec<usize>| vec![Some(Value::Choice { places, own: None })];
    let unknown = Answer::Reply(picked(vec![1]));
    let asked_choice = offer(vec![question("Which?", choice)]);
    assert_eq!(outcome(asked_choice, unknown), Outcome::Misfit);
    let no_options = Answer::Reply(picked(vec![0]));
    assert_eq!(outcome(offer(vec![yes_no()]), no_options), Outcome::Misfit);
}

#[test]
fn a_text_for_a_secret_question_does_not_fit_the_request() {
    // A secret never reaches the database, so a text for one would show what must stay hidden.
    let secret = Input::Text {
        secret: true,
        form: None,
        limits: Limits::default(),
        preset: None,
    };
    let text = Answer::Reply(vec![Some(Value::Text(owned("hunter2")))]);
    let asked = offer(vec![question("Password?", secret)]);
    assert_eq!(outcome(asked, text), Outcome::Misfit);
}

#[test]
fn a_number_or_own_words_for_a_secret_question_do_not_fit_either() {
    // Only the mark that a secret was given may be stored, so any other answer would show it.
    let secret = || Input::Text {
        secret: true,
        form: None,
        limits: Limits::default(),
        preset: None,
    };
    let number = Answer::Reply(vec![Some(Value::Number(Number::from(42)))]);
    let own_words = Answer::Reply(vec![Some(Value::Choice {
        places: Vec::new(),
        own: Some(owned("hunter2")),
    })]);
    let asked = offer(vec![question("Password?", secret())]);
    assert_eq!(outcome(asked, number), Outcome::Misfit);
    let asked = offer(vec![question("Password?", secret())]);
    assert_eq!(outcome(asked, own_words), Outcome::Misfit);
}

#[test]
fn an_empty_own_text_adds_no_word() {
    let option = Choice {
        label: owned("One"),
        about: None,
        preview: None,
    };
    let choice = Input::Choice {
        options: vec![option],
        several: true,
        own_text: true,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let answer = Answer::Reply(vec![Some(Value::Choice {
        places: vec![0],
        own: Some(String::new()),
    })]);
    let asked = offer(vec![question("Which?", choice)]);
    let expected = Outcome::Replied(vec![(owned("Which?"), Reply::Words(owned("One")))]);
    assert_eq!(outcome(asked, answer), expected);
}
