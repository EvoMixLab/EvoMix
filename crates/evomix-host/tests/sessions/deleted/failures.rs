//! What keeps a deletion from ending well, and what people learn of it.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;

use evomix_host::{DeleteError, Event, Host, NewSession, SessionId, SessionState, StoreError};
use sqlx::raw_sql;
use tokio::time::sleep;

use super::{A_MOMENT, answered, copies, database, delete, kill_watcher_of, last_agent};
use crate::TestResult;
use crate::attachments::attach;
use crate::support::{Computer, events_until, run_sql, say, until};

const LEFT: &str = "some programs that the agent started may still be running";

/// Fails to delete a session because something of its agents may still run.
async fn not_stopped(host: &Host, session: &SessionId) -> TestResult {
    match delete(host, session).await? {
        Err(DeleteError::NotStopped(reason)) => assert_eq!(reason, LEFT),
        other => return Err(format!("{other:?}").into()),
    }
    assert_eq!(host.sessions_after(0).await.sessions.len(), 1);
    Ok(())
}

#[tokio::test]
async fn an_agent_that_cannot_be_ended_keeps_its_session_until_a_person_knows() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "linger");
    answered(&host, &new).await?;

    let killed = async {
        sleep(A_MOMENT).await;
        kill_watcher_of(last_agent(&computer)?)
    };
    let (refused, killed) = tokio::join!(not_stopped(&host, &new.id), killed);

    refused?;
    killed?;
    let events = events_until(&host, &new.id, SessionState::Finished, false).await?;
    let ended = Event::Ended {
        status: LEFT.to_owned(),
        errors: String::new(),
    };
    assert_eq!(events.last(), Some(&ended));
    assert_eq!(delete(&host, &new.id).await??, []);
    assert_eq!(host.sessions_after(0).await.sessions, []);
    Ok(())
}

#[tokio::test]
async fn what_an_earlier_agent_has_left_counts_too() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say one");
    answered(&host, &new).await?;
    kill_watcher_of(last_agent(&computer)?)?;
    until(&host, &new.id, SessionState::Finished, false).await?;
    say(&host, &new.id, "say two").await?;
    until(&host, &new.id, SessionState::Finished, true).await?;

    not_stopped(&host, &new.id).await?;

    assert_eq!(delete(&host, &new.id).await??, []);
    Ok(())
}

#[tokio::test]
async fn a_deletion_that_cannot_be_stored_leaves_the_session_as_it_was() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let picture = attach(&computer, &host, "login.png").await?;
    let new = NewSession {
        attachments: vec![picture.id.clone()],
        ..computer.session("s", "say one")
    };
    answered(&host, &new).await?;
    let mut events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    let full = "CREATE TRIGGER full BEFORE DELETE ON session \
                BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";
    run_sql(&computer, full).await?;

    let refused = delete(&host, &new.id).await?;

    let Err(DeleteError::Store(failure)) = &refused else {
        return Err(format!("{refused:?}").into());
    };
    let failure = failure.to_string();
    assert!(failure.ends_with("the disk is full"), "{failure}");
    computer.assert_nothing_runs()?;
    events.push(Event::Stopped);
    let after = events_until(&host, &new.id, SessionState::Finished, false).await?;
    assert_eq!(after, events);
    assert_eq!(copies(&computer)?, [picture.id]);
    run_sql(&computer, "DROP TRIGGER full").await?;
    say(&host, &new.id, "say two").await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(delete(&host, &new.id).await??, []);
    Ok(())
}

#[tokio::test]
async fn a_copy_that_stays_is_told_and_goes_with_the_next_start() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let picture = attach(&computer, &host, "login.png").await?.id;
    let new = NewSession {
        attachments: vec![picture.clone()],
        ..computer.session("s", "say one")
    };
    answered(&host, &new).await?;
    let copy = computer.data().join("attachments").join(&picture);
    fs::set_permissions(&copy, Permissions::from_mode(0o500))?;

    let uncleaned = delete(&host, &new.id).await??;

    let [left] = &uncleaned[..] else {
        return Err(format!("{uncleaned:?}").into());
    };
    assert_eq!(left.attachment.as_ref(), Some(&picture));
    assert!(
        matches!(left.reason, StoreError::Removal { .. }),
        "{left:?}"
    );
    assert_eq!(host.sessions_after(0).await.sessions, []);
    host.close().await;
    fs::set_permissions(&copy, Permissions::from_mode(0o700))?;
    let host = computer.host().await?;
    assert_eq!(copies(&computer)?, [""; 0]);
    assert_eq!(host.keep_attachments(&[]).await, []);
    Ok(())
}

#[tokio::test]
async fn a_log_that_cannot_be_emptied_is_told() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "say one");
    answered(&host, &new).await?;
    host.stop(&new.id).await;
    let mut reader = database(&computer).await?;
    raw_sql("BEGIN; SELECT * FROM event")
        .execute(&mut reader)
        .await?;

    let uncleaned = delete(&host, &new.id).await??;

    let [left] = &uncleaned[..] else {
        return Err(format!("{uncleaned:?}").into());
    };
    assert_eq!(left.attachment, None);
    let reason = left.reason.to_string();
    assert!(reason.ends_with("its log cannot be emptied"), "{reason}");
    assert_eq!(host.sessions_after(0).await.sessions, []);
    Ok(())
}
