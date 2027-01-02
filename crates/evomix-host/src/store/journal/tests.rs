use std::path::Path;

use evomix_protocol::{AgentKind, Why};

use super::*;
use crate::store::state::tests::asked;

/// Stores a session with one message in this folder.
async fn created(folder: &Path) -> Result<(Store, Journal), SendError> {
    let store = Store::open(&folder.join("sessions.db")).await?;
    let new = NewSession {
        id: SessionId("s".to_owned()),
        agent: AgentKind::Codex,
        folder: folder.to_owned(),
        model: None,
        message: MessageId("m".to_owned()),
        text: "Fix the login".to_owned(),
        attachments: Vec::new(),
    };
    let journal = Journal::create(&store, &new, Vec::new()).await?;
    Ok((store, journal))
}

#[tokio::test]
async fn one_write_can_hold_many_events() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let (store, mut journal) = created(folder.path()).await?;

    journal.add(vec![Event::Waiting; 10_000]);
    assert!(journal.record().await);

    assert_eq!(journal.progress().borrow().number, 10_001);
    let last = store.events_after(&journal.session, 10_000).await?;
    assert_eq!(last.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_blocked_message_is_found_behind_a_long_answer() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let (store, mut journal) = created(folder.path()).await?;
    let id = journal.session().clone();
    let session = "a".to_owned();
    journal.add(vec![Event::Ready { session }, Event::Taken { through: 1 }]);
    // One read of all events would return fewer.
    journal.add(vec![Event::Text("piece".to_owned()); 2_000]);
    let message = |text: &str| Message {
        id: MessageId(text.to_owned()),
        text: text.to_owned(),
        attachments: Vec::new(),
    };
    for text in ["a secret", "go on", "another secret"] {
        journal.message(message(text)).await?;
    }
    let blocked = |number| Event::Blocked {
        first: number,
        through: number,
        reason: "it is a secret".to_owned(),
    };
    journal.end(vec![blocked(2004), blocked(2006)]).await;

    let stored = store.session(&id).await?;
    let (_, waiting) = Journal::go_on(&store, stored, None, message("and on")).await?;

    let expected = [(2005, message("go on")), (2009, message("and on"))];
    assert_eq!(waiting, expected);
    Ok(())
}

#[tokio::test]
async fn requests_keep_the_numbers_of_their_events_when_a_session_goes_on()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let (store, mut journal) = created(folder.path()).await?;
    let id = journal.session().clone();
    journal.add(vec![Event::Text("piece".to_owned()), asked("a")]);
    assert!(journal.record().await);
    assert_eq!(store.sessions_after(0).await.sessions[0].requests, [3]);

    journal.end(vec![Event::Stopped]).await;
    assert!(
        store.sessions_after(0).await.sessions[0]
            .requests
            .is_empty()
    );
    let stored = store.session(&id).await?;
    let message = Message {
        id: MessageId("n".to_owned()),
        text: "go on".to_owned(),
        attachments: Vec::new(),
    };
    let (mut journal, _) = Journal::go_on(&store, stored, None, message).await?;
    journal.add(vec![asked("b")]);
    assert!(journal.record().await);

    assert_eq!(store.sessions_after(0).await.sessions[0].requests, [6]);
    let last = store.events_after(&id, 5).await?;
    assert!(
        matches!(&last[..], [entry] if entry.event == asked("b")),
        "{last:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_request_with_the_identifier_of_an_open_one_ends_that_first()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let (store, mut journal) = created(folder.path()).await?;
    let over = |id: &str| Event::Withdrawn {
        id: id.to_owned(),
        why: Why::Over,
    };
    for (events, stored, open) in [
        (
            vec![asked("a"), asked("b"), asked("a")],
            vec![asked("a"), asked("b"), over("a"), asked("a")],
            [3, 5],
        ),
        (vec![asked("b")], vec![over("b"), asked("b")], [5, 7]),
    ] {
        let before = journal.number();
        journal.add(events);
        assert!(journal.record().await);

        let last = store.events_after(journal.session(), before).await?;
        let last: Vec<Event> = last.into_iter().map(|entry| entry.event).collect();
        assert_eq!(last, stored);
        assert_eq!(store.sessions_after(0).await.sessions[0].requests, open);
    }
    Ok(())
}

#[tokio::test]
async fn the_list_tells_only_what_it_shows() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let (store, mut journal) = created(folder.path()).await?;
    for (event, revision) in [
        (Event::Text("piece".to_owned()), 2),
        (Event::Taken { through: 1 }, 2),
        (Event::Waiting, 3),
        (Event::Waiting, 3),
        (Event::Text("piece".to_owned()), 4),
    ] {
        let case = format!("{event:?}");
        journal.add(vec![event]);
        assert!(journal.record().await);
        let list = store.sessions_after(0).await.sessions;
        assert_eq!(list[0].revision, revision, "{case}");
    }

    journal.end(vec![Event::Stopped]).await;
    let list = store.sessions_after(0).await.sessions;
    assert_eq!(list[0].revision, 5, "its state and its end are one change");
    Ok(())
}
