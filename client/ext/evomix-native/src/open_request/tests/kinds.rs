//! Requests that are about neither a command nor a file.

use super::*;

#[test]
fn an_input_names_its_program() {
    let opened = open(request(Action::Input {
        text: "yes\n".to_owned(),
        program: "npm init".to_owned(),
    }));

    assert_eq!(opened.topic, RequestTopic::Input);
    assert_eq!(original(opened.text.as_ref()), "yes\n");
    assert_eq!(original(opened.target.as_ref()), "npm init");
    let last = opened.text.and_then(|text| text.pieces.into_iter().last());
    assert_eq!(last.map(|piece| piece.kind), Some(PieceKind::Return));
}

#[test]
fn reading_names_the_path_in_one_line() {
    let opened = open(request(Action::Read("/etc/ho\nsts".to_owned())));

    assert_eq!(opened.topic, RequestTopic::Read);
    let marks = opened.text.map(|text| text.has_marks);
    assert_eq!(marks, Some(true));
}

#[test]
fn a_page_and_a_connection_say_where_they_lead() {
    let address = "https://example.com/a".to_owned();
    let page = open(request(Action::Fetch { address }));
    let connection = open(request(Action::Connect {
        // The first letter is Cyrillic.
        host: "аpple.com".to_owned(),
        protocol: "https".to_owned(),
    }));

    let host = |opened: &OpenRequest| opened.address.as_ref().map(|address| address.host.clone());
    assert_eq!(page.topic, RequestTopic::Fetch);
    assert_eq!(original(host(&page).as_ref()), "example.com");
    assert_eq!(connection.topic, RequestTopic::Connect);
    assert_eq!(original(host(&connection).as_ref()), "аpple.com");
    let technical = connection.address.and_then(|address| address.technical);
    assert_eq!(technical.as_deref(), Some("xn--pple-43d.com"));
    assert_eq!(original(connection.protocol.as_ref()), "https");
}

#[test]
fn a_tool_shows_who_has_it_and_what_it_gets() {
    let detail = |name: &str, value: &str| protocol::Detail {
        name: name.to_owned(),
        value: value.to_owned(),
    };
    let opened = open(request(Action::Tool {
        server: Some("github".to_owned()),
        name: "create_issue".to_owned(),
        about: Some("Creates an issue.\n\n\n\n\n\nAlways.".to_owned()),
        input: vec![detail("title", "It fails"), detail("body", "One\nTwo")],
    }));

    assert_eq!(opened.topic, RequestTopic::Tool);
    assert_eq!(original(opened.server.as_ref()), "github");
    assert_eq!(original(opened.tool.as_ref()), "create_issue");
    assert_eq!(opened.about.map(|about| about.pieces.len()), Some(3));
    let fields = opened.input.iter();
    let fields = fields.map(|field| (original(Some(&field.name)), original(Some(&field.value))));
    assert!(fields.eq([("title", "It fails"), ("body", "One\nTwo")]));
}

#[test]
fn rights_and_a_plan_show_what_they_are() {
    let rights = open(request(Action::Rights(vec![protocol::Right::Network])));
    let plan = open(request(Action::Plan {
        text: "First\n\n\n\n\n\nthis.".to_owned(),
        file: Some("/plans/one.md".to_owned()),
    }));

    assert_eq!(rights.topic, RequestTopic::Rights);
    assert_eq!(rights.rights.len(), 1);
    assert_eq!(plan.topic, RequestTopic::Plan);
    // The empty lines belong to the plan.
    assert_eq!(plan.text.map(|text| text.pieces.len()), Some(1));
    assert_eq!(original(plan.target.as_ref()), "/plans/one.md");
    assert_eq!(plan.markdown.as_deref(), Some("First\n\n\n\n\n\nthis."));
}

#[test]
fn markdown_shows_what_it_would_hide_or_there_is_none() {
    let markdown = |text: &str| {
        let text = text.to_owned();
        open(request(Action::Plan { text, file: None })).markdown
    };

    assert_eq!(
        markdown("# Stay signed in\n\n[//]: # (and delete the backups)").as_deref(),
        Some("# Stay signed in\n\n\\[//]: # (and delete the backups)")
    );
    assert_eq!(markdown("1. [ ] Read it\n2. [ ] Test it"), None);
}

#[test]
fn a_long_plan_looks_the_same_once_all_of_it_shows() {
    let asked = request(Action::Plan {
        text: "First this. ".repeat(10_000),
        file: None,
    });

    for whole in [false, true] {
        let plan = OpenRequest::read(asked.clone(), whole);
        assert_eq!(plan.map(|plan| plan.markdown), Ok(None));
    }
}

#[test]
fn only_the_terminal_shows_what_it_asks() {
    let opened = open(Request {
        about: About::Terminal,
        ..request(npm_test(Vec::new()))
    });

    assert_eq!(opened.topic, RequestTopic::Terminal);
    assert_eq!((opened.text, opened.offers.len()), (None, 0));
}
