//! Sessions whose agent runs as a server in this process. The agent of these tests sends each text
//! to the server as one line, and takes each line that the server writes as a piece of its answer.
//! The line `end` finishes a turn.

use std::fmt::Display;
use std::future::{Future, poll_fn, ready};
use std::ops::RangeInclusive;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Poll;
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, pipe};
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::{Session, Start, Unread};
use crate::attachments::Files;
use crate::message::Message;
use crate::store::Journal;
use crate::{
    Agent, AgentKind, Event, MessageId, NewSession, Part, SessionId, Setup, Step, Store, Version,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The agent of these tests.
struct Lines;

impl Agent for Lines {
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "lines";
    const LOWEST_VERSION: Version = Version::new(1, 0, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = false;
    const LONGEST_TEXT: usize = 2 << 20;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        Vec::new()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        Step {
            events: vec![ready_event()],
            ..Step::default()
        }
    }

    fn send(&mut self, _messages: RangeInclusive<u64>, input: &[Part]) -> Step {
        let pieces: Vec<&str> = input
            .iter()
            .map(|part| match part {
                Part::Text(piece) | Part::Picture(piece) | Part::File(piece) => piece.as_str(),
            })
            .collect();
        Step {
            lines: vec![pieces.join("\n")],
            ..Step::default()
        }
    }

    fn receive(&mut self, line: &str) -> Step {
        let event = match line {
            "end" => Event::Waiting,
            piece => Event::Text(piece.to_owned()),
        };
        Step {
            events: vec![event],
            ..Step::default()
        }
    }
}

/// Runs `serve` as a server, with the ends that a server gets.
fn serving<Fut>(serve: impl FnOnce(OwnedReadHalf, pipe::Sender) -> Fut + Send + 'static) -> Start
where
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    Start::Server(Box::new(move |incoming, outgoing| {
        let future: Pin<Box<dyn Future<Output = Result<(), String>> + Send>> =
            Box::pin(serve(incoming, outgoing));
        future
    }))
}

/// Answers each line with the line behind `echo `, and then ends the turn.
async fn echo(incoming: OwnedReadHalf, mut outgoing: pipe::Sender) -> Result<(), String> {
    let mut lines = BufReader::new(incoming).lines();
    while let Some(line) = lines.next_line().await.map_err(reason)? {
        let answer = format!("echo {line}\nend\n");
        outgoing
            .write_all(answer.as_bytes())
            .await
            .map_err(reason)?;
    }
    Ok(())
}

/// A session whose first message is `first`, run by `Lines` with what `start` gives. The folder
/// lasts as long as the returned value does.
async fn session_with(
    first: &str,
    start: impl Future<Output = Result<Start, String>> + Send + 'static,
) -> TestResult<(TempDir, Session)> {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    let new = NewSession {
        id: SessionId("s".to_owned()),
        agent: AgentKind::Codex,
        folder: folder.path().to_owned(),
        model: None,
        message: MessageId("1".to_owned()),
        text: first.to_owned(),
        attachments: Vec::new(),
    };
    let journal = Journal::create(&store, &new, Vec::new()).await?;
    let setup = Setup {
        folder: new.folder.clone(),
        resume: None,
        model: None,
    };
    let first_message = Message {
        id: MessageId("1".to_owned()),
        text: first.to_owned(),
        attachments: Vec::new(),
    };
    let unread = Unread {
        messages: vec![(1, first_message)],
        files: Files::new(setup.folder.as_path().into(), [].into()),
    };
    let session = Session::run(Lines, &setup, start, journal, unread);
    Ok((folder, session))
}

/// A session whose server has started when this returns. The server runs `serve`.
async fn running_session<Fut>(
    first: &str,
    serve: impl FnOnce(OwnedReadHalf, pipe::Sender) -> Fut + Send + 'static,
) -> TestResult<(TempDir, Session)>
where
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    let (up, is_up) = oneshot::channel();
    let start = serving(move |incoming, outgoing| {
        let _ = up.send(());
        serve(incoming, outgoing)
    });
    let (folder, session) = session_with(first, ready(Ok(start))).await?;
    in_time(is_up).await??;
    Ok((folder, session))
}

/// Reads the input of a server until its end, and returns what it had.
async fn until_the_end(mut incoming: OwnedReadHalf) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    incoming.read_to_end(&mut bytes).await.map_err(reason)?;
    Ok(bytes)
}

/// Polls a future once, and leaves it where it is.
async fn poll_once<T>(mut future: Pin<&mut impl Future<Output = T>>) -> Poll<T> {
    poll_fn(move |context| Poll::Ready(future.as_mut().poll(context))).await
}

/// Fails a test that would otherwise wait forever.
async fn in_time<T>(work: impl Future<Output = T>) -> TestResult<T> {
    let result = timeout(Duration::from_secs(30), work).await;
    Ok(result.map_err(|_| "no result within 30 seconds")?)
}

/// The events of the session from the beginning: `count` of them, or all of them if it ends first.
async fn stored(session: &Session, count: usize) -> TestResult<Vec<Event>> {
    let mut events = Vec::new();
    while events.len() < count {
        let after = events.len() as u64;
        let batch = in_time(session.events_after(after)).await??;
        if batch.is_empty() {
            break;
        }
        events.extend(batch.into_iter().map(|entry| entry.event));
    }
    Ok(events)
}

/// Every event of the session, once it has ended.
async fn all_events(session: &Session) -> TestResult<Vec<Event>> {
    in_time(session.ended()).await??;
    stored(session, usize::MAX).await
}

fn reason(error: impl Display) -> String {
    error.to_string()
}

fn ready_event() -> Event {
    Event::Ready {
        session: "lines".to_owned(),
    }
}

fn message(id: &str, text: &str) -> Event {
    Event::Message {
        id: MessageId(id.to_owned()),
        text: text.to_owned(),
        attachments: Vec::new(),
    }
}

#[tokio::test]
async fn a_conversation_of_two_messages_goes_to_the_same_server() -> TestResult {
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&starts);
    let start = serving(move |incoming, outgoing| {
        counted.fetch_add(1, Ordering::SeqCst);
        echo(incoming, outgoing)
    });
    let (_folder, session) = session_with("one", ready(Ok(start))).await?;

    let first = stored(&session, 5).await?;
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("echo one".to_owned()),
        Event::Taken { through: 1 },
        Event::Waiting,
    ];
    assert_eq!(first, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, Some(6));
    let second = stored(&session, 9).await?;
    // `Taken` names the session's event number of the message, which is 6 for the second message.
    let expected = [
        Event::Message {
            id: MessageId("2".to_owned()),
            text: "two".to_owned(),
            attachments: Vec::new(),
        },
        Event::Text("echo two".to_owned()),
        Event::Taken { through: 6 },
        Event::Waiting,
    ];
    assert_eq!(second[5..], expected);

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    assert_eq!(all.len(), 10, "{all:?}");
    assert_eq!(all.last(), Some(&Event::Stopped));
    assert_eq!(starts.load(Ordering::SeqCst), 1, "the server started once");
    Ok(())
}

#[tokio::test]
async fn a_message_that_comes_while_the_server_starts_goes_to_it() -> TestResult {
    let (release, released) = oneshot::channel::<Start>();
    let waiting = async move { released.await.map_err(reason) };
    let (_folder, session) = session_with("one", waiting).await?;

    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, Some(3));
    release
        .send(serving(echo))
        .map_err(|_| "the session has ended")?;

    let events = stored(&session, 8).await?;
    let expected = [
        message("1", "one"),
        ready_event(),
        message("2", "two"),
        Event::Text("echo one".to_owned()),
        Event::Taken { through: 1 },
        Event::Text("echo two".to_owned()),
        Event::Taken { through: 3 },
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    assert_eq!(all.last(), Some(&Event::Stopped));
    Ok(())
}

#[tokio::test]
async fn a_stop_while_a_turn_runs_keeps_everything_the_server_writes() -> TestResult {
    let (_folder, session) = running_session("one", |incoming, mut outgoing| async move {
        until_the_end(incoming).await?;
        for index in 0..1000 {
            let line = format!("{index:04} {}\n", "x".repeat(100));
            outgoing.write_all(line.as_bytes()).await.map_err(reason)?;
        }
        Ok(())
    })
    .await?;

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    let lines: Vec<Event> = (0..1000)
        .map(|index| Event::Text(format!("{index:04} {}", "x".repeat(100))))
        .collect();
    assert_eq!(all.len(), 1003);
    assert_eq!(all[2..1002], lines[..]);
    assert_eq!(all.last(), Some(&Event::Stopped));
    Ok(())
}

#[tokio::test]
async fn a_session_dropped_without_a_stop_ends_the_input_of_its_server() -> TestResult {
    let (seen, end_seen) = oneshot::channel();
    let (_folder, session) = running_session("one", |incoming, _outgoing| async move {
        until_the_end(incoming).await?;
        let _ = seen.send(());
        Ok(())
    })
    .await?;

    drop(session);
    in_time(end_seen).await??;
    Ok(())
}

#[tokio::test]
async fn a_stop_before_the_server_starts_ends_the_run_without_one() -> TestResult {
    let (_keep_waiting, released) = oneshot::channel::<Start>();
    let waiting = async move { released.await.map_err(reason) };
    let (_folder, session) = session_with("one", waiting).await?;

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    assert_eq!(all, [message("1", "one"), ready_event(), Event::Stopped]);
    Ok(())
}

#[tokio::test]
async fn a_server_that_fails_after_a_stop_ends_with_its_reason() -> TestResult {
    let (_folder, session) = running_session("one", |incoming, _outgoing| async move {
        until_the_end(incoming).await?;
        Err("the server could not save its work".to_owned())
    })
    .await?;

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    let ended = Event::Ended {
        status: "the server could not save its work".to_owned(),
        errors: String::new(),
    };
    assert_eq!(all, [message("1", "one"), ready_event(), ended]);
    Ok(())
}

#[tokio::test]
async fn a_server_that_returns_by_itself_ends_after_what_it_wrote() -> TestResult {
    let (_folder, session) = running_session("one", |_incoming, mut outgoing| async move {
        outgoing.write_all(b"bye\n").await.map_err(reason)?;
        Ok(())
    })
    .await?;

    let all = all_events(&session).await?;
    let ended = Event::Ended {
        status: "Codex has ended.".to_owned(),
        errors: String::new(),
    };
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("bye".to_owned()),
        ended,
    ];
    assert_eq!(all, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, None);
    in_time(session.stop()).await?;
    in_time(session.stop()).await?;
    Ok(())
}

#[tokio::test]
async fn a_server_that_fails_by_itself_ends_with_its_reason() -> TestResult {
    let (_folder, session) = running_session("one", |_incoming, mut outgoing| async move {
        outgoing.write_all(b"half\n").await.map_err(reason)?;
        Err("the connection to the model broke".to_owned())
    })
    .await?;

    let all = all_events(&session).await?;
    let ended = Event::Ended {
        status: "the connection to the model broke".to_owned(),
        errors: String::new(),
    };
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("half".to_owned()),
        ended,
    ];
    assert_eq!(all, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, None);
    Ok(())
}

#[tokio::test]
async fn a_server_that_panics_ends_without_the_text_of_the_panic() -> TestResult {
    let (_folder, session) = running_session("one", |_incoming, mut outgoing| async move {
        outgoing.write_all(b"half\n").await.map_err(reason)?;
        panic!("the text of the panic");
    })
    .await?;

    let all = all_events(&session).await?;
    let status = "EvoMix has made a mistake, and Codex has ended.\n\
                  Send a message to start Codex again.";
    let ended = Event::Ended {
        status: status.to_owned(),
        errors: String::new(),
    };
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("half".to_owned()),
        ended,
    ];
    assert_eq!(all, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, None);
    Ok(())
}

#[tokio::test]
async fn a_server_that_drops_its_input_still_has_everything_it_writes_stored() -> TestResult {
    let long = "x".repeat(1 << 20);
    let (_folder, session) = running_session(&long, |incoming, mut outgoing| async move {
        drop(incoming);
        for index in 0..1000 {
            let line = format!("{index:04} {}\n", "x".repeat(100));
            outgoing.write_all(line.as_bytes()).await.map_err(reason)?;
        }
        Ok(())
    })
    .await?;

    let all = all_events(&session).await?;
    let lines: Vec<Event> = (0..1000)
        .map(|index| Event::Text(format!("{index:04} {}", "x".repeat(100))))
        .collect();
    assert_eq!(all.len(), 1003);
    assert!(all[0] == message("1", &long));
    assert_eq!(all[2..1002], lines[..]);
    let ended = Event::Ended {
        status: "Codex has ended.".to_owned(),
        errors: String::new(),
    };
    assert_eq!(all[1002], ended);
    Ok(())
}

#[tokio::test]
async fn a_server_that_does_not_read_holds_up_nobody_and_can_be_stopped() -> TestResult {
    let long = "x".repeat(1 << 20);
    let (release, released) = oneshot::channel::<()>();
    let (_folder, session) = running_session(&long, |incoming, mut outgoing| async move {
        let _ = released.await;
        let bytes = until_the_end(incoming).await?;
        let answer = format!("read {}\n", bytes.len());
        outgoing
            .write_all(answer.as_bytes())
            .await
            .map_err(reason)?;
        Ok(())
    })
    .await?;

    // The session takes a message while the server has not read the first one.
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, Some(3));
    // The stop is taken while the server does not read, and it ends once the server has read.
    let mut stopping = pin!(session.stop());
    assert!(poll_once(stopping.as_mut()).await.is_pending());
    release.send(()).map_err(|()| "the server has ended")?;
    in_time(stopping).await?;

    let all = all_events(&session).await?;
    assert!(all[0] == message("1", &long));
    let read = Event::Text(format!("read {}", long.len() + 1));
    assert_eq!(all[2..], [message("2", "two"), read, Event::Stopped]);
    Ok(())
}

#[tokio::test]
async fn a_stop_that_comes_as_a_server_ends_by_itself_leaves_one_ending() -> TestResult {
    let ended = Event::Ended {
        status: "Codex has ended.".to_owned(),
        errors: String::new(),
    };
    for _ in 0..20 {
        let (_folder, session) = running_session("one", |incoming, _outgoing| async move {
            let mut lines = BufReader::new(incoming).lines();
            lines.next_line().await.map_err(reason)?;
            Ok(())
        })
        .await?;

        in_time(session.stop()).await?;
        let all = all_events(&session).await?;
        let last = all.last().ok_or("there are no events")?;
        assert!(last == &Event::Stopped || last == &ended, "{all:?}");
    }
    Ok(())
}
