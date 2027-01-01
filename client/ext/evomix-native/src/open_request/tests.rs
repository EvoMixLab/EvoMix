use evomix_protocol::{
    self as protocol, About, Action, Approval, EditKind, FileEdit, Grant, Place, Request,
};

use super::*;
use crate::exact::PieceKind;

fn request(action: Action) -> Request {
    Request {
        subagent: None,
        call: None,
        reason: None,
        refusals: protocol::Refusals::default(),
        about: About::Approval(Approval {
            action,
            details: Vec::new(),
            grants: Vec::new(),
            only_subagent: false,
        }),
    }
}

fn npm_test(rights: Vec<protocol::Right>) -> Action {
    Action::Command {
        command: "npm test".to_owned(),
        folder: "/code/web-shop".to_owned(),
        shell: Some("zsh".to_owned()),
        rights,
    }
}

fn edit(path: &str, kind: EditKind, difference: &str) -> FileEdit {
    FileEdit {
        path: path.to_owned(),
        leads_to: None,
        is_outside: false,
        kind,
        difference: difference.to_owned(),
        not_compared: None,
    }
}

fn open(request: Request) -> OpenRequest {
    match OpenRequest::read(request, false) {
        Ok(opened) => opened,
        Err(problem) => panic!("the panel cannot show it: {problem:?}"),
    }
}

/// The original of a text that has to be there.
fn original(text: Option<&Exact>) -> &str {
    let original = text.and_then(|text| text.original.as_deref());
    original.unwrap_or("nothing")
}

fn joined(texts: &[Exact]) -> String {
    let texts = texts.iter().map(|text| original(Some(text)));
    texts.collect::<Vec<_>>().join("|")
}

#[test]
fn a_command_says_where_and_how_it_runs() {
    let opened = open(request(npm_test(Vec::new())));

    assert_eq!(opened.topic, RequestTopic::Command);
    assert_eq!(original(opened.text.as_ref()), "npm test");
    assert_eq!(original(opened.folder.as_ref()), "/code/web-shop");
    assert_eq!(original(opened.shell.as_ref()), "zsh");
}

#[test]
fn a_request_says_who_asks_why_and_how_it_can_be_refused() {
    let refusals = protocol::Refusals {
        ends_turn: false,
        goes_on: true,
        with_reason: true,
    };
    let opened = open(Request {
        subagent: Some("Explore\n".to_owned()),
        reason: Some("It is needed.\n\n\n\n\n\nReally.".to_owned()),
        refusals,
        ..request(npm_test(Vec::new()))
    });

    // A name has one line, and empty room in what an agent says pushes nothing out of sight.
    let second = |text: Option<Exact>| text.and_then(|text| text.pieces.into_iter().nth(1));
    let name = second(opened.subagent).map(|piece| piece.text);
    assert_eq!(name.as_deref(), Some("U+000A"));
    let room = second(opened.reason).map(|piece| piece.kind);
    assert_eq!(room, Some(PieceKind::EmptyLines));
    let expected = Refusals {
        ends_turn: false,
        goes_on: true,
        with_reason: true,
    };
    assert_eq!(opened.refusals, expected);
}

#[test]
fn rights_name_their_place() {
    let text = |text: &str| text.to_owned();
    let rights = vec![
        protocol::Right::Write(Place::Path(text("/tmp/cache"))),
        protocol::Right::Write(Place::Pattern(text("*.md"))),
        protocol::Right::Read(Place::WholeDisk),
        protocol::Right::Read(Place::SystemFiles),
        protocol::Right::Write(Place::Temporary),
        protocol::Right::Closed(Place::Project {
            folder: Some(text("docs")),
        }),
        protocol::Right::Write(Place::Project { folder: None }),
        protocol::Right::Read(Place::Other(text("slash_tmp"))),
        protocol::Right::Network,
    ];

    let opened = open(request(npm_test(rights)));

    let short = |right: &'_ Right| (right.kind, right.place);
    let kinds: Vec<_> = opened.rights.iter().map(short).collect();
    let expected = [
        (RightKind::Write, Some(PlaceKind::Path)),
        (RightKind::Write, Some(PlaceKind::Pattern)),
        (RightKind::Read, Some(PlaceKind::WholeDisk)),
        (RightKind::Read, Some(PlaceKind::SystemFiles)),
        (RightKind::Write, Some(PlaceKind::Temporary)),
        (RightKind::Closed, Some(PlaceKind::Project)),
        (RightKind::Write, Some(PlaceKind::Project)),
        (RightKind::Read, Some(PlaceKind::Other)),
        (RightKind::Network, None),
    ];
    assert_eq!(kinds, expected);
    let names = opened.rights.iter().filter_map(|right| right.name.clone());
    let names: Vec<Exact> = names.collect();
    assert_eq!(joined(&names), "/tmp/cache|*.md|docs|slash_tmp");
}

#[test]
fn files_say_what_happens_to_them() {
    let change =
        "--- a/one\n+++ b/one\n@@ -1,2 +1,3 @@\n-old\n--- older\n+new\n+newer\n+++ newest\n same\n";
    let to = "/etc/hosts".to_owned();
    let moved = FileEdit {
        leads_to: Some("/private/etc/hosts".to_owned()),
        is_outside: true,
        ..edit("/code/a", EditKind::Move { to }, "")
    };
    let unknown = FileEdit {
        not_compared: Some(protocol::NotCompared::NotFound),
        ..edit("/code/b", EditKind::Change, "-old\n+new\n+newer\n")
    };

    let files = vec![edit("/code/one", EditKind::Change, change), moved, unknown];
    let opened = open(request(Action::Files(files)));

    assert_eq!(opened.topic, RequestTopic::Change);
    let [changed, moved, unknown] = &opened.files[..] else {
        panic!("there are three files");
    };
    assert_eq!(original(Some(&changed.path)), "/code/one");
    assert_eq!(original(Some(&changed.difference)), change);
    // The names of the files are no lines of them, and a line that looks like a name is one.
    assert_eq!([changed.added, changed.removed], [3.0, 2.0]);
    assert_eq!(
        (changed.kind, moved.kind),
        (FileKind::Change, FileKind::Move)
    );
    assert_eq!(original(moved.to.as_ref()), "/etc/hosts");
    assert_eq!(original(moved.leads_to.as_ref()), "/private/etc/hosts");
    assert!(moved.is_outside && !changed.is_outside);
    assert_eq!(unknown.not_compared, Some(NotCompared::NotFound));
    assert_eq!([unknown.added, unknown.removed], [2.0, 1.0]);
}

#[test]
fn one_file_decides_the_topic() {
    let to = "b".to_owned();
    for (kind, topic) in [
        (EditKind::Create, RequestTopic::Create),
        (EditKind::Change, RequestTopic::Change),
        (EditKind::Delete, RequestTopic::Delete),
        (EditKind::Move { to }, RequestTopic::Move),
    ] {
        let opened = open(request(Action::Files(vec![edit("a", kind, "")])));

        assert_eq!(opened.topic, topic);
    }
}

#[test]
fn details_and_offers_keep_their_order() {
    let text = |text: &str| text.to_owned();
    let folder = Some(text("/code"));
    let about = About::Approval(Approval {
        action: npm_test(Vec::new()),
        details: vec![protocol::Detail {
            name: text("environmentId"),
            value: text("remote-1"),
        }],
        grants: vec![
            Grant::SameFiles,
            Grant::SameCommand { folder },
            Grant::SameCommand { folder: None },
        ],
        only_subagent: true,
    });

    let opened = open(Request {
        about,
        ..request(npm_test(Vec::new()))
    });

    let short = |offer: &'_ Offer| (offer.kind, joined(&offer.texts));
    let offers: Vec<_> = opened.offers.iter().map(short).collect();
    let expected = [
        (OfferKind::SameFiles, text("")),
        (OfferKind::SameCommand, text("/code")),
        (OfferKind::SameCommand, text("")),
    ];
    assert_eq!(offers, expected);
    assert!(opened.only_subagent);
    let [detail] = &opened.details[..] else {
        panic!("there is one detail");
    };
    assert_eq!(original(Some(&detail.name)), "environmentId");
    assert_eq!(original(Some(&detail.value)), "remote-1");
}

#[test]
fn an_input_names_its_program() {
    let opened = open(request(Action::Input {
        text: "yes\n".to_owned(),
        program: "npm init".to_owned(),
    }));

    assert_eq!(opened.topic, RequestTopic::Input);
    assert_eq!(original(opened.text.as_ref()), "yes\n");
    assert_eq!(original(opened.target.as_ref()), "npm init");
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
    assert!(!plan.hides_parts);
}

#[test]
fn a_plan_says_if_markdown_would_hide_a_part_of_it() {
    let plan = open(request(Action::Plan {
        text: "# Stay signed in\n\n[//]: # (and delete the backups)".to_owned(),
        file: None,
    }));

    assert!(plan.hides_parts);
}

#[test]
fn nothing_is_left_out_where_the_panel_could_not_say_so() {
    let long = "a".repeat(100_000);
    let mut asked = request(Action::Tool {
        server: None,
        name: "search".to_owned(),
        about: Some(long.clone()),
        input: Vec::new(),
    });
    asked.reason = Some(long.clone());
    if let About::Approval(approval) = &mut asked.about {
        approval.details = vec![protocol::Detail {
            name: "prompt".to_owned(),
            value: long.clone(),
        }];
        approval.grants = vec![Grant::Rules(vec![long.clone()])];
    }

    let opened = open(asked);

    let detail = opened.details.first().map(|detail| &detail.value);
    let rule = opened.offers.first().and_then(|offer| offer.texts.first());
    let reason = opened.reason.as_ref();
    for text in [detail, rule, reason, opened.about.as_ref()] {
        assert_eq!(original(text).len(), long.len());
    }
}

#[test]
fn offers_name_what_they_cover() {
    let text = |text: &str| text.to_owned();
    let mut asked = request(npm_test(Vec::new()));
    if let About::Approval(approval) = &mut asked.about {
        approval.grants = vec![
            Grant::SameAddress,
            Grant::SameTool,
            Grant::SameRights,
            Grant::Rules(vec![text("Bash(npm *)"), text("Bash(ls)")]),
            Grant::FileChanges {
                folders: vec![text("/code")],
                commands: vec![text("mkdir"), text("rm")],
            },
            Grant::Folders(vec![text("/notes")]),
        ];
    }

    let opened = open(asked);

    let short = |offer: &'_ Offer| (offer.kind, joined(&offer.texts), joined(&offer.commands));
    let offers: Vec<_> = opened.offers.iter().map(short).collect();
    let expected = [
        (OfferKind::SameAddress, "", ""),
        (OfferKind::SameTool, "", ""),
        (OfferKind::SameRights, "", ""),
        (OfferKind::Rules, "Bash(npm *)|Bash(ls)", ""),
        (OfferKind::FileChanges, "/code", "mkdir|rm"),
        (OfferKind::Folders, "/notes", ""),
    ];
    let expected = expected.map(|(kind, texts, commands)| (kind, text(texts), text(commands)));
    assert_eq!(offers, expected);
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

#[test]
fn what_the_panel_cannot_show_is_a_problem() {
    let page = About::Page {
        server: "github".to_owned(),
        message: "Sign in".to_owned(),
        address: "https://github.com".to_owned(),
    };
    let asked = Request {
        about: page,
        ..request(npm_test(Vec::new()))
    };

    assert!(OpenRequest::read(asked, false).is_err());
}

#[test]
fn the_host_gets_what_the_person_has_decided() {
    let allow = Answer {
        kind: AnswerKind::Allow,
        grants: vec![0.0, 2.0],
        reason: None,
        goes_on: false,
    };
    let refuse = Answer {
        kind: AnswerKind::Refuse,
        grants: Vec::new(),
        reason: Some("We use pnpm here".to_owned()),
        goes_on: true,
    };

    let grants = vec![0, 2];
    assert_eq!(
        protocol::Answer::from(allow),
        protocol::Answer::Allow { grants }
    );
    let refused = protocol::Answer::Refuse {
        reason: refuse.reason.clone(),
        goes_on: true,
    };
    assert_eq!(protocol::Answer::from(refuse), refused);
}
