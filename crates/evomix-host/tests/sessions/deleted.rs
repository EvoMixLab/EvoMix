//! Deleting a session: its agent goes first, with everything that it has started.

mod failures;

use std::env;
use std::fs;
use std::future::pending;
use std::pin::pin;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use evomix_host::{
    AnswerError, DeleteError, Event, Host, NewSession, RenameError, SendError, SessionId,
    SessionState, StartError, StoreError, Uncleaned,
};
use evomix_protocol::Answer;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, query_scalar};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::time::sleep;

use crate::TestResult;
use crate::attachments::attach;
use crate::start::poll_once;
use crate::support::{Computer, in_time, send, until};

/// Long enough for a deletion to begin. The stand-in then `linger`s for a second before it ends.
const A_MOMENT: Duration = Duration::from_millis(200);

fn ps(process: u32, column: &str) -> TestResult<Output> {
    let column = format!("{column}=");
    let mut ps = Command::new("ps");
    Ok(ps
        .args(["-o", &column, "-p", &process.to_string()])
        .output()?)
}

fn is_running(process: u32) -> TestResult<bool> {
    Ok(ps(process, "pid")?.status.success())
}

/// Kills the program that would end this agent with everything that it has started.
fn kill_watcher_of(agent: u32) -> TestResult {
    let watcher = String::from_utf8(ps(agent, "ppid")?.stdout)?;
    let watcher = watcher.trim();
    assert_ne!(watcher, std::process::id().to_string(), "it has no watcher");
    assert!(
        Command::new("kill")
            .args(["-9", watcher])
            .status()?
            .success()
    );
    Ok(())
}

/// The process of the last agent that was started.
fn last_agent(computer: &Computer) -> TestResult<u32> {
    let (agent, _) = computer.starts()?.pop().ok_or("nothing was started")?;
    Ok(agent)
}

/// Starts a session, and waits until its agent has answered the first message.
async fn answered(host: &Host, new: &NewSession) -> TestResult {
    host.start(new.clone()).await?;
    until(host, &new.id, SessionState::Finished, true).await
}

async fn delete(
    host: &Host,
    session: &SessionId,
) -> TestResult<Result<Vec<Uncleaned>, DeleteError>> {
    in_time(host.delete(session)).await
}

async fn database(computer: &Computer) -> sqlx::Result<SqliteConnection> {
    let database = computer.data().join("sessions.db");
    SqliteConnectOptions::new()
        .filename(database)
        .connect()
        .await
}

/// Every row of every table, each with the name of its table.
async fn rows(computer: &Computer) -> TestResult<Vec<String>> {
    let mut connection = database(computer).await?;
    let tables = "SELECT name FROM sqlite_schema WHERE type = 'table'";
    let tables: Vec<String> = query_scalar(tables).fetch_all(&mut connection).await?;
    let mut rows = Vec::new();
    for table in tables {
        let columns = "SELECT group_concat(format('quote(\"%w\")', name), ' || '', '' || ') \
                       FROM pragma_table_info(?)";
        let columns = query_scalar(columns).bind(&table);
        let columns: String = columns.fetch_one(&mut connection).await?;
        let all = format!("SELECT '{table}: ' || {columns} FROM \"{table}\"");
        let all = query_scalar::<_, String>(AssertSqlSafe(all));
        rows.extend(all.fetch_all(&mut connection).await?);
    }
    connection.close().await?;
    Ok(rows)
}

/// The names in the folder of the copies.
fn copies(computer: &Computer) -> TestResult<Vec<String>> {
    let copies = fs::read_dir(computer.data().join("attachments"))?;
    let name = |copy: std::io::Result<fs::DirEntry>| -> TestResult<String> {
        Ok(copy?.file_name().to_string_lossy().into_owned())
    };
    copies.map(name).collect()
}

/// How long the log of the database is. Without a log, it is empty too.
fn log_length(computer: &Computer) -> u64 {
    let log = fs::metadata(computer.data().join("sessions.db-wal"));
    log.map_or(0, |log| log.len())
}

/// A session with a title of its own, a picture, a request that waits, and an agent at work that has
/// a program in the background. Returns the picture, the agent and the program.
async fn at_work(computer: &Computer, host: &Host, id: &str) -> TestResult<(String, u32, u32)> {
    let picture = attach(computer, host, &format!("{id}.png")).await?.id;
    let text = format!("ask to run: sleep 600 > /dev/null 2>&1 & echo $!\nask to change: {id}.txt");
    let new = NewSession {
        attachments: vec![picture.clone()],
        ..computer.session(id, &text)
    };
    host.start(new.clone()).await?;
    host.rename(&new.id, &format!("The title of {id}")).await?;
    let asked = in_time(async {
        let mut revision = 0;
        loop {
            let news = host.sessions_after(revision).await;
            revision = news.revision;
            let listed = news.sessions.into_iter().find(|listed| listed.id == new.id);
            if let Some([asked, _]) = listed.as_ref().map(|listed| &listed.requests[..]) {
                return *asked;
            }
        }
    })
    .await?;
    let yes = Answer::Allow { grants: Vec::new() };
    in_time(host.answer(&new.id, asked, yes)).await??;
    let mut last = asked;
    let program = in_time(async {
        loop {
            for entry in host.events_after(&new.id, last).await? {
                last = entry.number;
                if let Event::ToolFinished { output, .. } = entry.event {
                    return TestResult::Ok(output.trim().parse()?);
                }
            }
        }
    })
    .await??;
    Ok((picture, last_agent(computer)?, program))
}

#[tokio::test]
async fn a_deletion_takes_all_of_one_session_and_nothing_of_another() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let (_, agent, program) = at_work(&computer, &host, "gone").await?;
    let kept = at_work(&computer, &host, "kept").await?;
    assert!(is_running(agent)? && is_running(program)?);
    let rows_before = rows(&computer).await?.into_iter();
    let (gone, left): (Vec<_>, Vec<_>) = rows_before.partition(|row| row.contains("gone"));
    for table in ["session: ", "event: ", "attachment: "] {
        assert!(gone.iter().any(|row| row.starts_with(table)), "{gone:?}");
    }

    let uncleaned = delete(&host, &SessionId("gone".to_owned())).await??;

    assert_eq!(uncleaned, []);
    assert!(!is_running(agent)?, "the agent");
    assert!(!is_running(program)?, "what it has started");
    assert_eq!(rows(&computer).await?, left);
    assert_eq!(copies(&computer)?, [kept.0]);
    assert_eq!(log_length(&computer), 0);
    let listed = host.sessions_after(0).await.sessions;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].title, "The title of kept");
    assert!(is_running(kept.1)? && is_running(kept.2)?);
    host.close().await;
    Ok(())
}

#[tokio::test]
async fn whatever_comes_during_a_deletion_finds_the_session_gone() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let new = computer.session("s", "linger");
    answered(&host, &new).await?;
    let (id, yes) = (&new.id, Answer::Allow { grants: Vec::new() });

    let meanwhile = async {
        sleep(A_MOMENT).await;
        tokio::join!(
            delete(&host, id),
            send(&host, id, "late", "say hi"),
            in_time(host.start(new.clone())),
            in_time(host.answer(id, 1, yes)),
            in_time(host.rename(id, "Too late")),
            in_time(host.stop(id)),
        )
    };
    let (deleted, (again, sent, started, answered, renamed, stopped)) =
        tokio::join!(delete(&host, id), meanwhile);

    assert_eq!(deleted??, []);
    assert_eq!(again??, [], "deleting it again counts as done");
    let sent = sent?;
    assert!(
        matches!(sent, Err(SendError::Store(StoreError::Gone))),
        "{sent:?}"
    );
    let started = started?;
    assert!(
        matches!(started, Err(StartError::Store(StoreError::Gone))),
        "{started:?}"
    );
    let answered = answered?;
    assert!(
        matches!(answered, Err(AnswerError::Settled)),
        "{answered:?}"
    );
    // A new title needs no agent, so it does not wait for the deletion.
    let renamed = renamed?;
    assert!(
        matches!(renamed, Ok(()) | Err(RenameError::Store(StoreError::Gone))),
        "{renamed:?}"
    );
    stopped?;
    assert_eq!(host.sessions_after(0).await.sessions, []);
    assert_eq!(computer.starts()?.len(), 1);
    computer.assert_nothing_runs()
}

#[tokio::test]
async fn quitting_waits_for_a_deletion_that_nobody_waits_for() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let picture = attach(&computer, &host, "gone.png").await?;
    let new = NewSession {
        attachments: vec![picture.id],
        ..computer.session("gone", "linger")
    };
    answered(&host, &new).await?;

    assert!(poll_once(pin!(host.delete(&new.id))).await.is_pending());
    sleep(A_MOMENT).await;
    in_time(host.close()).await?;

    // Without another start, which would finish what is missing.
    computer.assert_nothing_runs()?;
    let mut rows = rows(&computer).await?;
    rows.retain(|row| row.contains("gone"));
    assert_eq!(rows, [""; 0]);
    assert_eq!(copies(&computer)?, [""; 0]);
    Ok(())
}

/// At every start, the app tells which drafts are left. What goes then is in the log, too.
#[tokio::test]
async fn cleaning_up_after_a_start_empties_the_log() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    let picture = attach(&computer, &host, "gone.png").await?;
    host.close().await;
    let host = computer.host().await?;

    assert_eq!(host.keep_attachments(&[]).await, []);

    assert!(
        !computer
            .data()
            .join("attachments")
            .join(picture.id)
            .exists()
    );
    assert_eq!(log_length(&computer), 0);
    Ok(())
}

/// Where the app that is killed finds its computer.
const COMPUTER: &str = "EVOMIX_TEST_COMPUTER";

#[tokio::test]
#[ignore = "runs until it is killed"]
async fn an_app_that_deletes_a_session() -> TestResult {
    let folder = env::var_os(COMPUTER).ok_or("there is no computer")?;
    let computer = Computer::of(folder.into());
    let host = computer.host().await?;
    let new = computer.session("s", "linger");
    answered(&host, &new).await?;
    let mut deleting = pin!(host.delete(&new.id));
    assert!(poll_once(deleting.as_mut()).await.is_pending());
    sleep(A_MOMENT).await;
    println!("\ndeleting");
    deleting.await?;
    println!("deleted");
    pending().await
}

#[tokio::test]
async fn an_app_that_is_killed_while_it_stops_the_agent_keeps_the_session() -> TestResult {
    let computer = Computer::new(&[])?;
    computer.trusting_host().await?.close().await;
    let mut app = tokio::process::Command::new(env::current_exe()?)
        .args(["deleted::an_app_that_deletes_a_session", "--exact"])
        .args(["--ignored", "--nocapture"])
        .env(COMPUTER, &computer.folder)
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let output = app.stdout.take().ok_or("the app has no output")?;
    let mut lines = BufReader::new(output).lines();
    in_time(async {
        while lines.next_line().await?.ok_or("the app has ended")? != "deleting" {}
        TestResult::Ok(())
    })
    .await??;
    app.kill().await?;

    let host = computer.host().await?;
    let session = SessionId("s".to_owned());
    let events = host.events_after(&session, 0).await?;
    let last = events.last().ok_or("there is no event")?;
    assert_eq!(last.event, Event::Interrupted);
    assert!(events.len() > 1, "{events:?}");
    in_time(async {
        while is_running(last_agent(&computer)?)? {
            sleep(Duration::from_millis(50)).await;
        }
        TestResult::Ok(())
    })
    .await??;
    assert_eq!(delete(&host, &session).await??, []);
    assert_eq!(host.sessions_after(0).await.sessions, []);
    Ok(())
}
