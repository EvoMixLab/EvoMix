//! Claude Code asks before it runs a command, with the fake program of the driver tests in its place.

use std::fs;

use evomix_host::{Event, Host, SessionId, SessionState};
use evomix_protocol::{About, Action, Answer};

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

/// What the request with this number is about.
async fn wanted(host: &Host, session: &SessionId, number: u64) -> TestResult<Action> {
    match host.request(session, number).await?.about {
        About::Approval(approval) => Ok(approval.action),
        about => Err(format!("an approval, not {about:?}").into()),
    }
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
