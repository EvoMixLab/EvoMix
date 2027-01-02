//! Codex wants more rights for its sandbox, before it does anything with them.

use evomix_host::{ApprovalMode, Event};
use evomix_protocol::{Action, Approval, Detail, Grant, Place, Request, Right};
use serde_json::{Value, json};

use super::{
    END, GO_ON, ONCE, RIGHTS, answers, approval, ask, asked, detail, for_the_session, interrupt,
    is_refused_with, only_approval, request,
};
use crate::TestResult;
use crate::recorded::with_approval;
use crate::replay::Talk;
use crate::thread::ready;

fn wants(permissions: Value) -> Value {
    json!({"environmentId": "local", "cwd": "/work", "permissions": permissions})
}

/// The same places come twice, as Codex 0.179.0 writes them.
fn network_and_files() -> Value {
    let place = |path: &str| json!({"type": "path", "path": path});
    json!({"network": {"enabled": true}, "fileSystem": {"read": ["/home"], "write": null,
        "entries": [{"access": "read", "path": place("/home")}]}})
}

/// What the person sees. Places in a project count from this folder.
fn rights(rights: Vec<Right>, more: Option<Detail>) -> Approval {
    let details = more.into_iter().chain([detail("cwd", "/work")]);
    Approval {
        details: details.collect(),
        ..approval(Action::Rights(rights), vec![Grant::SameRights])
    }
}

fn reads(path: &str) -> Right {
    Right::Read(Place::Path(path.to_owned()))
}

fn writes(path: &str) -> Right {
    Right::Write(Place::Path(path.to_owned()))
}

#[test]
fn rights_are_asked_for_without_a_call() -> TestResult {
    let mut talk = ready()?;
    ask(&mut talk, 0, RIGHTS, wants(network_and_files()));
    let expected = request(rights(vec![reads("/home"), Right::Network], None));
    assert_eq!(talk.take_events(), [asked(0, expected)]);
    Ok(())
}

/// Codex gets exactly what it has asked for, and nothing if the person refuses.
#[test]
fn every_answer_to_rights_has_its_line() -> TestResult {
    let gets = |permissions: Value, scope: &str| {
        let result = json!({"permissions": permissions, "scope": scope});
        json!({"id": 0, "result": result})
    };
    answers(
        |talk| ask(talk, 0, RIGHTS, wants(network_and_files())),
        [
            (ONCE, gets(network_and_files(), "turn")),
            (for_the_session(), gets(network_and_files(), "session")),
            (GO_ON, gets(json!({}), "turn")),
            (END, interrupt("turn-1")),
        ],
    )
}

#[test]
fn what_a_later_version_wants_besides_is_a_detail() -> TestResult {
    let mut talk = ready()?;
    let permissions = json!({"network": {"enabled": true}, "camera": true});
    ask(&mut talk, 0, RIGHTS, wants(permissions));
    let expected = rights(vec![Right::Network], Some(detail("camera", "true")));
    assert_eq!(only_approval(&mut talk)?, expected);
    Ok(())
}

#[test]
fn rights_that_nobody_can_read_are_not_granted() -> TestResult {
    let says_nothing = "Codex asked without saying what it wants to do.\nEvoMix refused it.";
    let none = "Codex has not said which rights it wants.";
    for (permissions, missing) in [
        (json!(null), "The request has no `permissions`."),
        (json!({}), none),
        (json!({"network": null, "fileSystem": null}), none),
        (json!({"network": {"enabled": false}}), none),
        (json!({"camera": true}), none),
    ] {
        let mut talk = ready()?;
        ask(&mut talk, 0, RIGHTS, wants(permissions));
        let result = json!({"permissions": {}, "scope": "turn"});
        is_refused_with(&mut talk, &result, &format!("{says_nothing}\n{missing}"))?;
    }
    Ok(())
}

/// Like the other recordings of a real Codex 0.179.0 with a stand-in for its model.
#[test]
fn more_rights_are_allowed_and_refused() -> TestResult {
    let mut talk = Talk::start(with_approval(ApprovalMode::Auto), None, None);

    let events = talk.replay(include_str!("../recordings/permissions.txt"))?;

    let asks = |id, why: &str, wanted| {
        let request = Request {
            reason: Some(why.to_owned()),
            ..request(rights(wanted, None))
        };
        asked(id, request)
    };
    let build = vec![reads("/home"), writes("/tmp-of-codex"), Right::Network];
    let expected = [
        crate::recorded::ready("00000000-0000-7000-8000-000000000200"),
        asks(0, "To build it", build),
        asks(1, "To change the home folder", vec![writes("/home")]),
        asks(2, "To look around", vec![Right::Network]),
        asks(3, "To look around again", vec![Right::Network]),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}
