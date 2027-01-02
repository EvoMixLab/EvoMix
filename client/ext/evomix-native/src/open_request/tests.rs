mod kinds;
mod long;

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
    let target = EditKind::Move {
        to,
        leads_to: Some("/private/etc/hosts".to_owned()),
    };
    let moved = FileEdit {
        leads_to: Some("/code/real-a".to_owned()),
        is_outside: true,
        ..edit("/code/a", target, "")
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
    assert_eq!(original(moved.leads_to.as_ref()), "/code/real-a");
    assert_eq!(original(moved.to_leads_to.as_ref()), "/private/etc/hosts");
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
        (EditKind::Replace, RequestTopic::Change),
        (EditKind::Delete, RequestTopic::Delete),
        (EditKind::Move { to, leads_to: None }, RequestTopic::Move),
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
            Grant::MoreFolders(vec![text("/shared")]),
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
        (OfferKind::MoreFolders, "/shared", ""),
    ];
    let expected = expected.map(|(kind, texts, commands)| (kind, text(texts), text(commands)));
    assert_eq!(offers, expected);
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
