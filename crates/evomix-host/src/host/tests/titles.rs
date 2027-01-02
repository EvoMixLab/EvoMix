use sqlx::sqlite::SqliteConnectOptions;

use super::*;
use crate::SessionSummary;

/// The only session, as the list has it.
async fn listed(host: &Host) -> TestResult<SessionSummary> {
    let sessions = host.sessions_after(0).await.sessions.into_iter();
    Ok(sessions.last().ok_or("the list is empty")?)
}

/// What people see, and what they would see without a title of their own.
async fn titles(host: &Host) -> TestResult<(String, String)> {
    let listed = listed(host).await?;
    Ok((listed.title, listed.automatic_title))
}

fn both(title: &str, automatic: &str) -> (String, String) {
    (title.to_owned(), automatic.to_owned())
}

#[tokio::test]
async fn a_given_title_counts_until_it_is_taken_back() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let _journal = journal(&host).await?;
    let before = listed(&host).await?;
    assert_eq!(before.title, before.automatic_title);

    host.rename(&session(), " The\tlogin \n page ").await?;
    let renamed = in_time(host.sessions_after(before.revision))
        .await?
        .sessions;
    let expected = SessionSummary {
        title: "The login page".to_owned(),
        revision: before.revision + 1,
        ..before.clone()
    };
    assert_eq!(renamed, [expected]);

    host.rename(&session(), " \n").await?;
    let taken_back = in_time(host.sessions_after(before.revision + 1))
        .await?
        .sessions;
    let expected = SessionSummary {
        revision: before.revision + 2,
        ..before
    };
    assert_eq!(taken_back, [expected]);
    // A new title is no event of the conversation.
    assert_eq!(host.events_before(&session(), u64::MAX).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_working_agent_and_a_restart_keep_the_given_title() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let mut journal = journal(&host).await?;
    host.rename(&session(), "The login page").await?;
    let expected = both("The login page", "Fix the login");

    for _ in 0..10 {
        journal.add(vec![Event::Text("Done. ".to_owned()); 99]);
        journal.add(vec![Event::Waiting]);
        assert!(journal.record().await);
        assert_eq!(titles(&host).await?, expected);
    }
    host.rename(&session(), "The last one wins").await?;
    journal.end(vec![Event::Waiting]).await;
    host.close().await;

    let host = open(&folder).await?;
    let expected = both("The last one wins", "Fix the login");
    assert_eq!(titles(&host).await?, expected);
    host.rename(&session(), "").await?;
    let expected = both("Fix the login", "Fix the login");
    assert_eq!(titles(&host).await?, expected);
    Ok(())
}

/// A session from before the list has no title until its next message.
#[tokio::test]
async fn an_automatic_title_that_comes_later_waits_behind_the_given_one() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let mut journal = journal_with(&host, "").await?;
    assert_eq!(titles(&host).await?, both("", ""));
    host.rename(&session(), "The login page").await?;

    let (id, text) = (MessageId("n".to_owned()), "Fix the login".to_owned());
    let attachments = Vec::new();
    journal.add(vec![Event::Message {
        id,
        text,
        attachments,
    }]);
    assert!(journal.record().await);

    let expected = both("The login page", "Fix the login");
    assert_eq!(titles(&host).await?, expected);
    Ok(())
}

#[tokio::test]
async fn a_title_that_is_refused_changes_nothing() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let _journal = journal(&host).await?;
    host.rename(&session(), "The login page").await?;
    let before = listed(&host).await?;

    let too_long = host.rename(&session(), &"é".repeat(201)).await;
    assert!(
        matches!(too_long, Err(RenameError::TooLong { allowed: 200 })),
        "{too_long:?}"
    );
    let unknown = host.rename(&SessionId("other".to_owned()), "Title").await;
    assert!(matches!(unknown, Err(RenameError::Store(_))), "{unknown:?}");
    let full = "CREATE TRIGGER full BEFORE UPDATE ON session \
                BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";
    let database = SqliteConnectOptions::new().filename(folder.path().join("sessions.db"));
    let mut connection = database.connect().await?;
    sqlx::raw_sql(full).execute(&mut connection).await?;
    connection.close().await?;
    let unstored = host.rename(&session(), "Title").await;
    let reason = unstored.err().ok_or("it was stored")?.to_string();
    assert!(reason.contains("the disk is full"), "{reason}");

    assert_eq!(listed(&host).await?, before);
    Ok(())
}

#[tokio::test]
async fn a_title_is_kept_even_if_nobody_waits_for_it() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let _journal = journal(&host).await?;
    let revision = listed(&host).await?.revision;

    let (session, title) = (session(), "The login page");
    {
        let mut renaming = pin!(host.rename(&session, title));
        let poll = poll_fn(|context| Poll::Ready(renaming.as_mut().poll(context))).await;
        assert!(poll.is_pending(), "{poll:?}");
    }

    let renamed = in_time(host.sessions_after(revision)).await?.sessions;
    assert_eq!(renamed[0].title, title);
    Ok(())
}
