//! Claude Code asks before it runs a command, with the fake program of the driver tests in its place.

use std::fs;

use evomix_host::{Event, Host, SessionId, SessionState};
use evomix_protocol::{About, Action, Answer, Approval, EditKind, FileEdit, Grant};
use serde_json::{Value, json};

use crate::TestResult;
use crate::claude::Fake;
use crate::support::{in_time, say, until};

/// The number of the next request after this event.
async fn asked_after(host: &Host, session: &SessionId, mut last: u64) -> TestResult<u64> {
    let search = async {
        loop {
            for entry in host.events_after(session, last).await? {
                last = entry.number;
                if matches!(entry.event, Event::Asked { .. }) {
                    return TestResult::Ok(last);
                }
            }
        }
    };
    in_time(search).await?
}

async fn approval(host: &Host, session: &SessionId, number: u64) -> TestResult<Approval> {
    match host.request(session, number).await?.about {
        About::Approval(approval) => Ok(approval),
        about => Err(format!("an approval, not {about:?}").into()),
    }
}

/// What the request with this number is about.
async fn wanted(host: &Host, session: &SessionId, number: u64) -> TestResult<Action> {
    Ok(approval(host, session, number).await?.action)
}

/// The command is the one that the person has seen, in the folder where Claude Code works.
#[tokio::test]
async fn a_command_of_claude_code_runs_only_after_a_yes() -> TestResult {
    let fake = Fake::new(&[])?;
    let host = fake.computer.trusting_host().await?;
    let folder = fs::canonicalize(fake.computer.project())?;
    let refusal = Answer::Refuse {
        reason: Some("Not yet".to_owned()),
        goes_on: true,
    };
    let new = fake.claude_session("s", "ask to run: touch refused");
    host.start(new.clone()).await?;
    let yes = Answer::Allow { grants: Vec::new() };
    let mut last = 0;
    for (file, answer, runs) in [("refused", refusal, false), ("allowed", yes, true)] {
        if last > 0 {
            say(&host, &new.id, &format!("ask to run: touch {file}")).await?;
        }
        last = asked_after(&host, &new.id, last).await?;
        let expected = Action::Command {
            command: format!("touch {file}"),
            folder: folder.display().to_string(),
            shell: None,
            rights: Vec::new(),
        };
        assert_eq!(wanted(&host, &new.id, last).await?, expected);
        assert!(!folder.join(file).exists(), "nobody has decided yet");

        in_time(host.answer(&new.id, last, answer)).await??;
        until(&host, &new.id, SessionState::Finished, true).await?;
        assert_eq!(folder.join(file).exists(), runs, "{file}");
    }
    Ok(())
}

/// The profile of the person can set another home folder than the one of EvoMix.
#[tokio::test]
async fn claude_code_searches_in_its_own_home_folder() -> TestResult {
    let fake = Fake::new(&[])?;
    let host = fake.computer.trusting_host().await?;
    let new = fake.claude_session("s", "ask to search: ~/notes");
    host.start(new.clone()).await?;
    let request = asked_after(&host, &new.id, 0).await?;
    let notes = fs::canonicalize(&fake.home)?.join("notes");
    let place = notes.display().to_string();
    assert_eq!(wanted(&host, &new.id, request).await?, Action::Read(place));

    let yes = Answer::Allow { grants: Vec::new() };
    in_time(host.answer(&new.id, request, yes)).await??;
    until(&host, &new.id, SessionState::Finished, true).await?;
    Ok(())
}

/// It asks to take one word away. What the person sees is what it would do: the line break goes too.
#[tokio::test]
async fn an_edit_shows_where_it_is_and_all_that_goes() -> TestResult {
    let fake = Fake::new(&[])?;
    let host = fake.computer.trusting_host().await?;
    let place = fs::canonicalize(fake.computer.project())?.join("notes.txt");
    fs::write(&place, "1\n2\n3\n4\n5 five\n6\n7\n8\n9\n")?;
    let new = fake.claude_session("s", "ask to cut: five");
    host.start(new.clone()).await?;
    let request = asked_after(&host, &new.id, 0).await?;
    let edit = FileEdit {
        path: place.display().to_string(),
        leads_to: None,
        is_outside: false,
        kind: EditKind::Change,
        difference: "@@ -2,8 +2,7 @@\n 2\n 3\n 4\n-5 five\n-6\n+5 6\n 7\n 8\n 9\n".to_owned(),
        not_compared: None,
    };
    let expected = Action::Files(vec![edit]);
    assert_eq!(wanted(&host, &new.id, request).await?, expected);

    let refusal = Answer::Refuse {
        reason: None,
        goes_on: true,
    };
    in_time(host.answer(&new.id, request, refusal)).await??;
    until(&host, &new.id, SessionState::Finished, true).await?;
    Ok(())
}

/// By itself, Claude Code would go on in the mode that allows all changes, also after a new start.
#[tokio::test]
async fn what_is_allowed_for_the_session_ends_with_claude_code() -> TestResult {
    let fake = Fake::new(&[])?;
    let host = fake.computer.trusting_host().await?;
    let new = fake.claude_session("s", "ask to run: mkdir made");
    host.start(new.clone()).await?;
    let request = asked_after(&host, &new.id, 0).await?;
    let grants = approval(&host, &new.id, request).await?.grants;
    let folder = fs::canonicalize(fake.computer.project())?;
    let is_offered = matches!(grants.as_slice(), [Grant::FileChanges { folders, .. }, Grant::MoreFolders(added)]
        if *folders == [folder.display().to_string()] && *added == ["/added"]);
    assert!(is_offered, "{grants:?}");

    let all = Answer::Allow { grants: vec![0, 1] };
    in_time(host.answer(&new.id, request, all)).await??;
    until(&host, &new.id, SessionState::Finished, true).await?;
    let updates = json!([
        {"type": "setMode", "mode": "acceptEdits", "destination": "session"},
        {"type": "addDirectories", "directories": ["/added"], "destination": "session"},
    ]);
    let decision = json!({"behavior": "allow", "updatedPermissions": updates});
    // Claude Code waits for 23 days.
    let decided = json!({"event": "decided", "limit": 2_000_000, "decision": decision});
    assert_eq!(fake.recorded("decided"), [decided]);

    for words in ["say hi", "think"] {
        host.stop(&new.id).await;
        say(&host, &new.id, words).await?;
        until(&host, &new.id, SessionState::Finished, true).await?;
    }
    let starts = fake.starts();
    let modes = starts
        .iter()
        .map(|start| &start["options"]["permission-mode"]);
    let modes: Vec<_> = modes.collect();
    assert_eq!(modes, [&Value::Null, &json!("manual"), &json!("manual")]);
    host.close().await;
    Ok(())
}
