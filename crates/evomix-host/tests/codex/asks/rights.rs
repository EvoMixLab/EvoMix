use evomix_protocol::{Action, Detail, Place, Right};
use serde_json::{Value, json};

use super::{COMMAND, ask, command, detail, is_refused, only_approval, with};
use crate::TestResult;
use crate::thread::ready;

/// A command that asks for these rights.
fn asks_for(rights: Value) -> Value {
    with(command("ls"), "additionalPermissions", rights)
}

fn rights(profile: Value) -> TestResult<(Vec<Right>, Vec<Detail>)> {
    let mut talk = ready()?;
    ask(&mut talk, 0, COMMAND, asks_for(profile));
    let approval = only_approval(&mut talk)?;
    match approval.action {
        Action::Command { rights, .. } => Ok((rights, approval.details)),
        other => Err(format!("{other:?}").into()),
    }
}

fn entry(access: &str, path: Value) -> Value {
    json!({"access": access, "path": path})
}

fn special(value: Value) -> Value {
    json!({"type": "special", "value": value})
}

fn path(path: &str) -> Place {
    Place::Path(path.to_owned())
}

#[test]
fn every_place_has_its_own_name() -> TestResult {
    let project = |folder: Option<&str>| Place::Project {
        folder: folder.map(ToOwned::to_owned),
    };
    let other = |name: &str| Place::Other(name.to_owned());
    for (place, expected) in [
        (json!({"type": "path", "path": "/a b"}), path("/a b")),
        (
            json!({"type": "glob_pattern", "pattern": "**/*.env"}),
            Place::Pattern("**/*.env".to_owned()),
        ),
        (special(json!({"kind": "root"})), Place::WholeDisk),
        (special(json!({"kind": "minimal"})), Place::SystemFiles),
        (special(json!({"kind": "project_roots"})), project(None)),
        (
            special(json!({"kind": "project_roots", "subpath": ""})),
            project(None),
        ),
        (
            special(json!({"kind": "project_roots", "subpath": "docs"})),
            project(Some("docs")),
        ),
        (special(json!({"kind": "tmpdir"})), Place::Temporary),
        (special(json!({"kind": "slash_tmp"})), Place::Temporary),
        (
            special(json!({"kind": "unknown", "path": ":cloud"})),
            other(":cloud"),
        ),
        (
            special(json!({"kind": "unknown", "path": ":cloud", "subpath": "a"})),
            other(":cloud/a"),
        ),
        (
            special(json!({"kind": "project_roots", "subpath": "docs/new"})),
            project(Some("docs/new")),
        ),
        // These lead out of the project.
        (
            special(json!({"kind": "project_roots", "subpath": "~/.ssh"})),
            other(r#"{"kind":"project_roots","subpath":"~/.ssh"}"#),
        ),
        (
            special(json!({"kind": "project_roots", "subpath": "docs/../../other"})),
            other(r#"{"kind":"project_roots","subpath":"docs/../../other"}"#),
        ),
        (
            special(json!({"kind": "project_roots", "subpath": "/etc"})),
            other(r#"{"kind":"project_roots","subpath":"/etc"}"#),
        ),
        // What a later version adds shows as it came.
        (
            special(json!({"kind": "home"})),
            other(r#"{"kind":"home"}"#),
        ),
        (
            special(json!({"kind": "root", "subpath": "a"})),
            other(r#"{"kind":"root","subpath":"a"}"#),
        ),
    ] {
        let case = place.to_string();
        let files = json!({"entries": [entry("write", place)]});
        let found = rights(json!({"fileSystem": files, "network": null}))?;
        assert_eq!(found, (vec![Right::Write(expected)], Vec::new()), "{case}");
    }
    Ok(())
}

#[test]
fn rights_keep_their_order_and_come_once() -> TestResult {
    let place = |path: &str| json!({"type": "path", "path": path});
    let files = json!({
        "read": ["/a", "/d"],
        "write": ["/b"],
        "entries": [entry("read", place("/a")), entry("write", place("/b")),
            entry("deny", place("/c")), entry("write", special(json!({"kind": "tmpdir"}))),
            entry("write", special(json!({"kind": "slash_tmp"})))],
    });
    let profile = json!({"network": {"enabled": true}, "fileSystem": files});
    let expected = vec![
        Right::Read(path("/a")),
        Right::Write(path("/b")),
        Right::Closed(path("/c")),
        Right::Write(Place::Temporary),
        Right::Read(path("/d")),
        Right::Network,
    ];
    assert_eq!(rights(profile)?, (expected, Vec::new()));
    Ok(())
}

#[test]
fn what_is_no_right_is_a_detail() -> TestResult {
    let files = json!({"globScanMaxDepth": 3, "read": null, "write": null, "entries": null});
    let network = json!({"enabled": false, "hosts": ["example.com"]});
    let profile = json!({"fileSystem": files, "network": network, "camera": true});
    let expected = vec![
        detail("globScanMaxDepth", "3"),
        detail("hosts", r#"["example.com"]"#),
        detail("camera", "true"),
    ];
    assert_eq!(rights(profile)?, (Vec::new(), expected));
    assert_eq!(rights(json!({}))?, (Vec::new(), Vec::new()));
    Ok(())
}

#[test]
fn rights_that_cannot_be_read_in_full_are_refused() -> TestResult {
    let place = json!({"type": "path", "path": "/a"});
    let more = json!({"access": "read", "path": place, "until": "tomorrow"});
    let more_of_the_path = json!({"type": "path", "path": "/a", "host": "b"});
    for entry in [
        entry("execute", place),
        entry("read", json!({"type": "drive", "drive": "C"})),
        entry("read", more_of_the_path),
        more,
    ] {
        let case = entry.to_string();
        let mut talk = ready()?;
        let files = json!({"fileSystem": {"entries": [entry]}});
        ask(&mut talk, 0, COMMAND, asks_for(files));
        let events = talk.take_events();
        let declined = json!({"id": 0, "result": {"decision": "decline"}});
        assert_eq!(talk.take_lines()?, [declined], "{case}");
        let says_nothing = "Codex asked without saying what it wants to do.\nEvoMix refused it.\n\
            EvoMix cannot read its `entries`: unknown ";
        let is_named = matches!(events.as_slice(), [evomix_host::Event::Failed(reason)]
            if reason.starts_with(says_nothing));
        assert!(is_named, "{case}: {events:?}");
    }
    let mut talk = ready()?;
    ask(&mut talk, 0, COMMAND, asks_for(json!("all")));
    let reason = "Codex asked without saying what it wants to do.\nEvoMix refused it.\n\
        EvoMix cannot read its `additionalPermissions`: invalid type: string \"all\", expected a map";
    is_refused(&mut talk, reason)
}
