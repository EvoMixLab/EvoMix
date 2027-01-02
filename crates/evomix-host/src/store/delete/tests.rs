//! What the tables have after a session was deleted, and who learns of it.

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use evomix_protocol::{AgentKind, Attachment, AttachmentCopy, AttachmentKind, SessionNews};
use sqlx::{AssertSqlSafe, query_scalar, raw_sql};
use tempfile::TempDir;
use tokio::time::timeout;

use super::*;
use crate::store::Journal;
use crate::store::state::tests::asked;
use crate::{Event, MessageId, NewSession};

pub type Tried<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub fn session(word: &str) -> SessionId {
    SessionId(format!("{word}-session"))
}

/// Begins a session that is in every table. Everything in it has this word.
pub async fn begin(store: &Store, word: &str, number: usize) -> Tried<Journal> {
    let picture = Attachment {
        id: format!("{number:0>32}"),
        kind: AttachmentKind::Picture,
        name: format!("{word}.png"),
        path: Some(format!("/pictures/{word}.png")),
        size: Some(1),
        modified: None,
        copy: Some(AttachmentCopy {
            file: format!("{word}.png"),
            converted: false,
        }),
    };
    store.add_attachment(&picture).await?;
    let new = NewSession {
        id: session(word),
        agent: AgentKind::Codex,
        folder: format!("/code/{word}").into(),
        model: Some(format!("{word}-model")),
        message: MessageId(format!("{word}-message")),
        text: format!("{word} is the first message"),
        attachments: vec![picture.id.clone()],
    };
    let journal = Journal::create(store, &new, vec![picture]).await?;
    let title = format!("{word} has a title of its own");
    store.rename(&new.id, Some(title)).await?;
    Ok(journal)
}

/// What an agent does in one turn, with this word in everything.
pub fn work(word: &str, turn: usize) -> Vec<Event> {
    let id = format!("{word}-{turn}");
    vec![
        Event::Ready {
            session: format!("{word}-conversation"),
        },
        Event::Taken { through: 1 },
        Event::ToolStarted {
            id: id.clone(),
            tool: format!("{word}-tool"),
            input: format!("{word} ").repeat(1 + turn * 7),
        },
        Event::ToolFinished {
            id: id.clone(),
            output: format!("{word} ").repeat(1 + turn * 97),
            failed: false,
        },
        asked(&id),
        Event::Text(format!("{word} ").repeat(1 + turn * 31)),
    ]
}

/// A database with the sessions `gone` and `kept`, in which nothing runs any more.
async fn two_sessions() -> Tried<(TempDir, Store)> {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    for (number, word) in ["gone", "kept"].into_iter().enumerate() {
        let mut journal = begin(&store, word, number).await?;
        journal.add(work(word, 1));
        journal.end(vec![Event::Stopped]).await;
    }
    Ok((folder, store))
}

/// Every row of every table, as SQL writes it.
async fn rows(store: &Store) -> Tried<BTreeMap<String, Vec<String>>> {
    let tables = "SELECT name FROM sqlite_schema WHERE type = 'table'";
    let tables: Vec<String> = query_scalar(tables).fetch_all(&store.pool).await?;
    let mut rows = BTreeMap::new();
    for table in tables {
        let columns = "SELECT group_concat(format('quote(\"%w\")', name), ' || '', '' || ') \
                       FROM pragma_table_info(?)";
        let columns: String = query_scalar(columns)
            .bind(&table)
            .fetch_one(&store.pool)
            .await?;
        let all = format!("SELECT {columns} FROM \"{table}\"");
        let all = query_scalar(AssertSqlSafe(all)).fetch_all(&store.pool);
        rows.insert(table, all.await?);
    }
    Ok(rows)
}

#[tokio::test]
async fn a_deleted_session_leaves_no_row_in_any_table() -> Tried {
    let (_folder, store) = two_sessions().await?;
    let before = rows(&store).await?;
    let refers = "SELECT m.name FROM sqlite_schema AS m JOIN pragma_foreign_key_list(m.name) AS f \
                  WHERE m.type = 'table' AND f.\"table\" = 'session'";
    let refers: Vec<String> = query_scalar(refers).fetch_all(&store.pool).await?;
    assert!(refers.len() >= 2, "{refers:?}");
    for table in refers {
        let has_row = before[&table].iter().any(|row| row.contains("gone"));
        assert!(has_row, "`begin` has to write a row of the table {table}");
    }

    store.delete(&session("gone")).await?;

    let mut expected = before;
    for (table, rows) in &mut expected {
        // The record of an attachment stays until its copy is gone.
        rows.retain(|row| table == "attachment" || !row.contains("gone"));
        for row in rows {
            *row = row.replace("'gone-session'", "NULL");
        }
    }
    assert_eq!(rows(&store).await?, expected);
    Ok(())
}

#[tokio::test]
async fn whoever_follows_the_list_learns_of_a_deletion_once() -> Tried {
    let (_folder, store) = two_sessions().await?;
    let before = store.sessions_after(0).await;
    let revision = before.revision;

    store.delete(&session("gone")).await?;

    let told = timeout(Duration::from_secs(10), store.sessions_after(revision)).await?;
    let expected = SessionNews {
        sessions: Vec::new(),
        gone: vec![session("gone")],
        revision: revision + 1,
    };
    assert_eq!(told, expected);
    // Whoever asks for everything does not know the session.
    let all = SessionNews {
        sessions: before.sessions[1..].to_vec(),
        gone: Vec::new(),
        revision: revision + 1,
    };
    assert_eq!(store.sessions_after(0).await, all);

    store.delete(&session("gone")).await?;
    store.rename(&session("kept"), None).await?;
    let later = store.sessions_after(revision + 1).await;
    assert_eq!((later.gone, later.revision), (Vec::new(), revision + 2));
    assert_eq!(later.sessions.len(), 1);
    Ok(())
}

#[tokio::test]
async fn nobody_can_use_a_deleted_session() -> Tried {
    let (_folder, store) = two_sessions().await?;
    let gone = session("gone");
    let last = store.session(&gone).await?.number;
    let (waiting, id) = (store.clone(), gone.clone());
    let waiting = tokio::spawn(async move { waiting.written_after(&id, last).await });

    store.delete(&gone).await?;

    let waiting = timeout(Duration::from_secs(10), waiting).await??;
    assert_eq!(waiting, Err(StoreError::Gone));
    for read in [
        store.events_after(&gone, 0).await,
        store.events_before(&gone, last).await,
        store.event(&gone, 1).await.map(Vec::from_iter),
    ] {
        assert_eq!(read, Err(StoreError::Gone));
    }
    assert!(!store.events_after(&session("kept"), 0).await?.is_empty());

    let refused = async |store: &Store| {
        let renamed = store.rename(&gone, None).await.err();
        [renamed, store.session(&gone).await.err()]
    };
    let both = [Some(StoreError::Gone), Some(StoreError::Gone)];
    assert_eq!(refused(&store).await, both);
    store.close().await;
    let next = Store::open(store.path()).await?;
    assert_eq!(refused(&next).await, both, "after a restart");
    Ok(())
}

#[tokio::test]
async fn a_deletion_that_cannot_be_stored_changes_nothing() -> Tried {
    let at_once = "CREATE TRIGGER full BEFORE DELETE ON session \
                   BEGIN SELECT RAISE(FAIL, 'the disk is full'); END;";
    // Refuses only when the transaction commits, as a full disk does.
    let at_commit = "CREATE TABLE wanted (id TEXT PRIMARY KEY); \
                     CREATE TABLE owed (id TEXT REFERENCES wanted DEFERRABLE INITIALLY DEFERRED); \
                     CREATE TRIGGER late AFTER DELETE ON session \
                     BEGIN INSERT INTO owed VALUES (OLD.id); END;";
    for (refuse, reason) in [(at_once, "the disk is full"), (at_commit, "FOREIGN KEY")] {
        let (_folder, store) = two_sessions().await?;
        raw_sql(refuse).execute(&store.pool).await?;
        let before = (rows(&store).await?, store.sessions_after(0).await);

        let refused = store.delete(&session("gone")).await;

        let refused = refused.err().ok_or("it was deleted")?.to_string();
        assert!(refused.contains(reason), "{refused}");
        let after = (rows(&store).await?, store.sessions_after(0).await);
        assert_eq!(after, before, "{reason}");
        assert!(!store.has_traces().await?, "{reason}");
        assert!(!store.events_after(&session("gone"), 0).await?.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn a_deletion_ends_even_if_nobody_waits_for_it() -> Tried {
    let (_folder, store) = two_sessions().await?;
    let revision = store.sessions_after(0).await.revision;
    let gone = session("gone");
    {
        let mut deleting = pin!(store.delete(&gone));
        let poll = poll_fn(|context| Poll::Ready(deleting.as_mut().poll(context))).await;
        assert!(poll.is_pending(), "{poll:?}");
    }

    let news = timeout(Duration::from_secs(10), store.sessions_after(revision)).await?;
    assert_eq!(news.gone, [gone]);
    Ok(())
}
