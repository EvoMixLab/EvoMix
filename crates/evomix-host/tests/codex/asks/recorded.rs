//! Sessions of a real Codex 0.179.0 whose model was a stand-in, so that it asks for what a test
//! needs. Otherwise they were made like the other recordings.

use evomix_host::{ApprovalMode, Event};
use evomix_protocol::{
    About, Action, Approval, EditKind, FileEdit, Grant, Place, Refusals, Request, Right,
};

use super::withdrawn::withdrawn;
use super::{approval, asked, request};
use crate::TestResult;
use crate::recorded::{changed, finished, ready, started, with_approval};
use crate::replay::Talk;

pub(super) const OUTSIDE: &str = "May I run this outside of the sandbox?";

pub(super) fn command(line: &str, rights: Vec<Right>) -> Approval {
    let folder = "/work".to_owned();
    let same = Grant::SameCommand {
        folder: Some(folder.clone()),
    };
    let action = Action::Command {
        command: line.to_owned(),
        folder,
        shell: Some("/bin/zsh".to_owned()),
        rights,
    };
    approval(action, vec![same])
}

fn files(files: &[(&str, EditKind, &str)]) -> Approval {
    let edit = |(path, kind, difference): &(&str, EditKind, &str)| FileEdit {
        path: (*path).to_owned(),
        leads_to: None,
        is_outside: false,
        kind: kind.clone(),
        difference: (*difference).to_owned(),
        not_compared: None,
    };
    let files = files.iter().map(edit).collect();
    approval(Action::Files(files), vec![Grant::SameFiles])
}

pub(super) fn asks(id: u64, call: &str, reason: Option<&str>, approval: Approval) -> Event {
    let request = Request {
        call: Some(call.to_owned()),
        reason: reason.map(ToOwned::to_owned),
        ..request(approval)
    };
    asked(id, request)
}

/// How a command begins, and that Codex asks for it.
fn run(id: u64, call: &str, command_line: &str) -> [Event; 2] {
    let line = format!("/bin/zsh -lc '{command_line}'");
    let approval = command(command_line, Vec::new());
    [
        started(call, "shell", &line),
        asks(id, call, Some(OUTSIDE), approval),
    ]
}

#[test]
fn commands_are_allowed_and_refused() -> TestResult {
    let mut talk = Talk::start(with_approval(ApprovalMode::Auto), None, None);

    let events = talk.replay(include_str!("../recordings/commands.txt"))?;

    let rights = vec![
        Right::Write(Place::Path("/home".to_owned())),
        Right::Network,
    ];
    let why = "May I use the network and change the home folder?";
    let expected = [
        vec![
            ready("00000000-0000-7000-8000-000000000020"),
            started("call-1-0", "shell", "/bin/zsh -lc 'cat old.txt'"),
            asks(0, "call-1-0", Some(why), command("cat old.txt", rights)),
            finished("call-1-0", "old\n", false),
        ],
        run(1, "call-2-0", "echo one").to_vec(),
        vec![
            finished("call-2-0", "one\n", false),
            // It was allowed for the session, so Codex does not ask again.
            started("call-3-0", "shell", "/bin/zsh -lc 'echo one'"),
            finished("call-3-0", "one\n", false),
        ],
        run(2, "call-4-0", "echo two").to_vec(),
        vec![finished("call-4-0", "", true)],
        run(3, "call-5-1", "echo four").to_vec(),
        run(4, "call-5-0", "echo three").to_vec(),
        vec![
            // The refusal of request 4 ends the turn.
            withdrawn(3),
            finished("call-5-0", "", true),
            finished("call-5-1", "", true),
            Event::Waiting,
        ],
    ];
    assert_eq!(events, expected.concat());
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

#[test]
fn changes_to_files_are_allowed_and_refused() -> TestResult {
    let mut talk = Talk::start(with_approval(ApprovalMode::ReadOnly), None, None);

    let events = talk.replay(include_str!("../recordings/files.txt"))?;

    let new = "@@ -0,0 +1,2 @@\n+one\n+two\n";
    let second = "@@ -1,2 +1,2 @@\n one\n-two\n+three\n";
    let moved = "@@ -1 +1 @@\n-old\n+moved\n";
    let third = "@@ -1,2 +1,2 @@\n one\n-three\n+four\n";
    let gone = "@@ -1,2 +0,0 @@\n-first\n-second\n\\ No newline at end of file\n";
    let to = EditKind::Move {
        to: "/work/moved.txt".to_owned(),
        leads_to: None,
    };
    let two = [
        ("/work/new.txt", EditKind::Change, second),
        ("/work/old.txt", to, moved),
    ];
    let patch = |call: &str, input: &str| started(call, "apply_patch", input);
    let both = format!(
        "update /work/new.txt\n{second}\nupdate /work/old.txt -> /work/moved.txt\n{moved}\n\n\
         Moved to: /work/moved.txt"
    );
    let expected = [
        ready("00000000-0000-7000-8000-000000000030"),
        patch("call-1-0", "add /work/new.txt\none\ntwo\n"),
        asks(
            0,
            "call-1-0",
            None,
            files(&[("/work/new.txt", EditKind::Create, new)]),
        ),
        finished("call-1-0", "", false),
        changed("/work/new.txt"),
        patch("call-2-0", &both),
        asks(1, "call-2-0", None, files(&two)),
        finished("call-2-0", "", false),
        changed("/work/new.txt"),
        changed("/work/old.txt"),
        changed("/work/moved.txt"),
        // This file was allowed for the session, so Codex does not ask again.
        patch("call-3-0", &format!("update /work/new.txt\n{third}")),
        finished("call-3-0", "", false),
        changed("/work/new.txt"),
        patch("call-4-0", "delete /work/gone.txt\nfirst\nsecond"),
        asks(
            2,
            "call-4-0",
            None,
            files(&[("/work/gone.txt", EditKind::Delete, gone)]),
        ),
        finished("call-4-0", "", true),
        patch("call-5-0", "add /work/refused.txt\nno\n"),
        asks(
            3,
            "call-5-0",
            None,
            files(&[(
                "/work/refused.txt",
                EditKind::Create,
                "@@ -0,0 +1 @@\n+no\n",
            )]),
        ),
        // Codex does not say any more how this call has ended.
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

#[test]
fn a_subagent_asks_and_goes_on_after_a_refusal() -> TestResult {
    let mut talk = Talk::start(with_approval(ApprovalMode::ReadOnly), None, None);

    let events = talk.replay(include_str!("../recordings/subagent.txt"))?;

    let from = |id, reason: Option<&str>, approval: Approval| {
        let request = Request {
            subagent: Some("look_inside".to_owned()),
            call: None,
            reason: reason.map(ToOwned::to_owned),
            refusals: Refusals {
                goes_on: true,
                ..Refusals::default()
            },
            about: About::Approval(Approval {
                only_subagent: true,
                ..approval
            }),
        };
        asked(id, request)
    };
    let new = ("/work/new.txt", EditKind::Create, "@@ -0,0 +1 @@\n+one\n");
    let expected = [
        ready("00000000-0000-7000-8000-000000000040"),
        from(0, Some(OUTSIDE), command("echo inside", Vec::new())),
        from(1, None, files(&[new])),
        Event::Text("Done.".to_owned()),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

/// The model has let a script go on, and this asks in the next turn. Codex then names the first turn,
/// and the refusal has to end the one that runs.
#[test]
fn a_script_asks_in_a_later_turn() -> TestResult {
    let mut talk = Talk::start(with_approval(ApprovalMode::ReadOnly), None, None);

    let events = talk.replay(include_str!("../recordings/late.txt"))?;

    let new = ("/work/late.txt", EditKind::Create, "@@ -0,0 +1 @@\n+late\n");
    let expected = [
        ready("00000000-0000-7000-8000-000000000050"),
        Event::Text("Done.".to_owned()),
        Event::Waiting,
        started("exec-1", "shell", "/bin/zsh -lc 'echo late'"),
        asks(0, "exec-1", Some(OUTSIDE), command("echo late", Vec::new())),
        finished("exec-1", "late\n", false),
        started("exec-2", "apply_patch", "add /work/late.txt\nlate\n"),
        asks(1, "exec-2", None, files(&[new])),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}

/// The model of this session was a real one.
#[test]
fn a_model_reads_that_both_were_refused() -> TestResult {
    let codex = crate::recorded::codex(ApprovalMode::ReadOnly);
    let mut talk = Talk::start(codex, None, crate::recorded::MODEL);

    let events = talk.replay(include_str!("../recordings/approval.txt"))?;

    let why = "Do you want to allow creating other.txt with this escalated shell command?";
    let new = ("/work/notes.txt", EditKind::Create, "@@ -0,0 +1 @@\n+hi\n");
    let expected = [
        ready("00000000-0000-7000-8000-000000000007"),
        started("call-5", "apply_patch", "add /work/notes.txt\nhi\n"),
        asks(0, "call-5", None, files(&[new])),
        finished("call-5", "", true),
        crate::recorded::usage(6998, 108),
        started("call-6", "shell", "/bin/zsh -lc 'touch other.txt'"),
        asks(
            1,
            "call-6",
            Some(why),
            command("touch other.txt", Vec::new()),
        ),
        finished("call-6", "", true),
        crate::recorded::usage(7122, 128),
    ];
    let (before, after) = events.split_at(expected.len());
    assert_eq!(before, expected);
    let said = after.iter().filter_map(|event| match event {
        Event::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let said: String = said.collect();
    let answer = "Both actions were declined, so neither `notes.txt` nor `other.txt` was created.";
    assert_eq!(said, answer);
    assert_eq!(after.last(), Some(&Event::Waiting));
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}
