use evomix_protocol::{Action, EditKind, FileEdit, Grant, Request};
use serde_json::{Value, json};

use super::withdrawn::interrupted;
use super::{
    END, FILES, approval, ask, asked, begin_program, decisions, detail, is_refused, line_for,
    only_approval, request,
};
use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{end_turn, item, ready, start_turn};

const NOT_SAID: &str = "Codex asked without saying what it wants to do.\nEvoMix refused it.\n\
    Codex has not said what it wants to change in which files.";

/// Codex reports a change, as it does before it asks for it.
fn begin(talk: &mut Talk, changes: &Value) {
    change(talk, "item/started", changes, "inProgress");
}

fn change(talk: &mut Talk, method: &str, changes: &Value, status: &str) {
    let call = json!({"type": "fileChange", "id": "call-1", "changes": changes, "status": status});
    item(talk, method, call);
}

fn new_file(text: &str) -> Value {
    json!([{"path": "/work/a.txt", "kind": {"type": "add"}, "diff": text}])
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

/// What the person sees of these changes.
fn shown(changes: &Value) -> TestResult<Vec<FileEdit>> {
    let mut talk = ready()?;
    begin(&mut talk, changes);
    talk.take_events();
    ask(&mut talk, 0, FILES, json!({"grantRoot": null}));
    match only_approval(&mut talk)?.action {
        Action::Files(files) => Ok(files),
        other => Err(format!("{other:?}").into()),
    }
}

#[test]
fn a_change_is_asked_for_with_its_call_and_the_same_files_as_a_grant() -> TestResult {
    let mut talk = ready()?;
    begin(&mut talk, &new_file("one\n"));
    talk.take_events();

    ask(&mut talk, 0, FILES, json!({"grantRoot": null}));

    let created = edit("/work/a.txt", EditKind::Create, "@@ -0,0 +1 @@\n+one\n");
    let files = approval(Action::Files(vec![created]), vec![Grant::SameFiles]);
    let expected = Request {
        call: Some("call-1".to_owned()),
        ..request(files)
    };
    assert_eq!(talk.take_events(), [asked(0, expected)]);
    Ok(())
}

#[test]
fn every_answer_to_a_change_has_its_line() -> TestResult {
    decisions(|talk| {
        begin(talk, &new_file("one\n"));
        ask(talk, 0, FILES, json!({}));
    })
}

/// Codex forgets the permission if it gives a reason. With a folder, it would be for all of it.
#[test]
fn a_change_with_a_reason_or_for_a_folder_has_no_grant() -> TestResult {
    let outside = json!({"reason": "It is outside"});
    for (params, details) in [
        (outside, Vec::new()),
        (
            json!({"grantRoot": "/other"}),
            vec![detail("grantRoot", "/other")],
        ),
    ] {
        let mut talk = ready()?;
        begin(&mut talk, &new_file("one\n"));
        talk.take_events();
        ask(&mut talk, 0, FILES, params);
        let approval = only_approval(&mut talk)?;
        assert_eq!((approval.grants, approval.details), (Vec::new(), details));
    }
    Ok(())
}

#[test]
fn a_new_or_deleted_file_becomes_a_difference() -> TestResult {
    for (text, lines, after) in [
        ("one\n", "1", "?one\n"),
        ("one\ntwo\n", "1,2", "?one\n?two\n"),
        ("one", "1", "?one\n\\ No newline at end of file\n"),
        (
            "\n\none",
            "1,3",
            "?\n?\n?one\n\\ No newline at end of file\n",
        ),
        ("one\r\ntwo\r\n", "1,2", "?one\r\n?two\r\n"),
    ] {
        let difference = |head: String, sign: &str| head + &after.replace('?', sign);
        let created = difference(format!("@@ -0,0 +{lines} @@\n"), "+");
        let expected = edit("/work/a.txt", EditKind::Create, &created);
        assert_eq!(shown(&new_file(text))?, [expected], "{text:?}");

        let gone = json!([{"path": "/work/a.txt", "kind": {"type": "delete"}, "diff": text}]);
        let deleted = difference(format!("@@ -{lines} +0,0 @@\n"), "-");
        let expected = edit("/work/a.txt", EditKind::Delete, &deleted);
        assert_eq!(shown(&gone)?, [expected], "{text:?}");
    }
    let empty = edit("/work/a.txt", EditKind::Create, "");
    assert_eq!(shown(&new_file(""))?, [empty]);
    Ok(())
}

#[test]
fn several_changes_keep_their_order_and_their_differences() -> TestResult {
    let hunk = "@@ -1 +1 @@\n-old\n+new\n";
    // Codex adds the new name to the difference of a file that it moves.
    let moved = format!("{hunk}\n\nMoved to: /work/c.txt");
    let changes = json!([
        {"path": "/work/b.txt", "kind": {"type": "update", "move_path": "/work/c.txt"},
            "diff": moved},
        {"path": "/work/a.txt", "kind": {"type": "update", "move_path": null}, "diff": hunk},
        {"path": "/work/d.txt", "kind": {"type": "update", "move_path": "/work/e.txt"},
            "diff": "\n\nMoved to: /work/e.txt"},
    ]);
    let to = |path: &str| EditKind::Move {
        to: path.to_owned(),
        leads_to: None,
    };
    let expected = [
        edit("/work/b.txt", to("/work/c.txt"), hunk),
        edit("/work/a.txt", EditKind::Change, hunk),
        edit("/work/d.txt", to("/work/e.txt"), ""),
    ];
    assert_eq!(shown(&changes)?, expected);
    Ok(())
}

/// Codex also ends a line there, and writes the next one right behind it. Its sign would get lost. And
/// with a line end of Windows in its place, a comment can end earlier than before.
#[test]
fn a_line_that_ends_with_a_carriage_return_has_a_line_of_its_own() -> TestResult {
    let hunk = "@@ -1,2 +1,3 @@\n-// off\r+// off\r\n+evil();\r main();\r\n";
    let separated = "@@ -1,2 +1,3 @@\n-// off\r␍\n+// off\r\n+evil();\r␍\n main();\r\n";
    let moved = format!("{hunk}\n\nMoved to: /work/b.txt");
    let to = EditKind::Move {
        to: "/work/b.txt".to_owned(),
        leads_to: None,
    };
    for (diff, target, kind) in [
        (hunk, None, EditKind::Change),
        (moved.as_str(), Some("/work/b.txt"), to),
    ] {
        let kinds = json!({"type": "update", "move_path": target});
        let changes = json!([{"path": "/work/a.txt", "kind": kinds, "diff": diff}]);
        assert_eq!(shown(&changes)?, [edit("/work/a.txt", kind, separated)]);
    }
    Ok(())
}

/// The person has to see what a later version of Codex says about a change.
#[test]
fn what_evomix_does_not_know_about_a_change_is_a_detail() -> TestResult {
    let mut talk = ready()?;
    let call = json!({"type": "fileChange", "id": "call-1", "status": "inProgress",
        "startedAtMs": 0, "completedAtMs": null, "environmentId": "cloud-7",
        "changes": [{"path": "/work/a.txt", "diff": "one\n", "mode": "100755",
            "kind": {"type": "add", "overwrites": true}}]});
    item(&mut talk, "item/started", call);
    talk.take_events();
    ask(&mut talk, 0, FILES, json!({}));
    let expected = [
        detail("environmentId", "cloud-7"),
        detail("overwrites", "true"),
        detail("mode", "100755"),
    ];
    assert_eq!(only_approval(&mut talk)?.details, expected);
    Ok(())
}

#[test]
fn a_change_that_cannot_be_read_is_refused() -> TestResult {
    let says_nothing = "Codex asked without saying what it wants to do.\nEvoMix refused it.";
    let cannot = "Codex asked for something that EvoMix cannot show.\nEvoMix refused it.";
    for (change, reason) in [
        (
            json!({"kind": {"type": "add"}, "diff": ""}),
            format!("{says_nothing}\nThe request has no `path`."),
        ),
        (
            json!({"path": "/work/a.txt", "kind": {"type": "add"}}),
            format!("{says_nothing}\nThe request has no `diff`."),
        ),
        (
            json!({"path": "/work/a.txt", "kind": {"type": "link"}, "diff": "/etc"}),
            format!("{cannot}\na change of the kind link"),
        ),
    ] {
        let mut talk = ready()?;
        begin(&mut talk, &json!([change]));
        talk.take_events();
        ask(&mut talk, 0, FILES, json!({}));
        is_refused(&mut talk, &reason)?;
    }
    Ok(())
}

#[test]
fn a_change_that_codex_has_not_reported_is_refused() -> TestResult {
    let nothing: fn(&mut Talk) = |_| {};
    let before = [
        nothing,
        |talk| begin(talk, &json!([])),
        // Once it is done, a request cannot be about it any more.
        |talk| {
            begin(talk, &new_file("one\n"));
            change(talk, "item/completed", &new_file("one\n"), "completed");
        },
        // The request could mean either of them.
        |talk| {
            begin(talk, &new_file("one\n"));
            begin(talk, &new_file("two\n"));
        },
    ];
    for before in before {
        let mut talk = ready()?;
        before(&mut talk);
        talk.take_events();
        ask(&mut talk, 0, FILES, json!({}));
        is_refused(&mut talk, NOT_SAID)?;
    }
    Ok(())
}

#[test]
fn the_changes_of_another_thread_do_not_count() -> TestResult {
    let mut talk = ready()?;
    let call = json!({"type": "fileChange", "id": "call-1", "changes": new_file("one\n"),
        "status": "inProgress"});
    let params = json!({"threadId": "other", "turnId": "turn-1", "item": call});
    crate::thread::notify(&mut talk, "item/started", params);
    ask(&mut talk, 0, FILES, json!({}));
    is_refused(&mut talk, NOT_SAID)
}

#[test]
fn a_change_stays_known_until_it_is_done() -> TestResult {
    let mut talk = ready()?;
    start_turn(&mut talk, "turn-1");
    begin(&mut talk, &new_file("one\n"));
    begin_program(&mut talk, "another call with the same name");
    // A script can go on in the next turn, whatever happens to a subagent.
    end_turn(&mut talk, "turn-1");
    start_turn(&mut talk, "turn-2");
    let turn = json!({"id": "turn-9", "status": "interrupted", "error": null});
    let params = json!({"threadId": "other", "turn": turn});
    crate::thread::notify(&mut talk, "turn/completed", params);
    talk.take_events();
    for decision in ["accept", "accept"] {
        ask(&mut talk, 0, FILES, json!({}));
        let expected = json!({"id": 0, "result": {"decision": decision}});
        assert_eq!(line_for(&mut talk, &super::ONCE)?, expected);
    }
    Ok(())
}

/// Codex does not say that such a change is done, and it can be large.
#[test]
fn a_change_is_forgotten_with_the_turn_that_its_refusal_ends() -> TestResult {
    let mut talk = ready()?;
    start_turn(&mut talk, "turn-1");
    begin(&mut talk, &new_file("one\n"));
    ask(&mut talk, 0, FILES, json!({}));
    assert_eq!(line_for(&mut talk, &END)?["result"]["decision"], "cancel");
    interrupted(&mut talk, "turn-1");
    talk.take_events();

    ask(&mut talk, 0, FILES, json!({}));
    is_refused(&mut talk, NOT_SAID)
}
