//! Sessions whose agent runs as a server in this process. The agent of these tests sends each text
//! to the server as one line, and takes each line that the server writes as a piece of its answer.
//! The line `end` finishes a turn, `asked <id>` asks a question, `secret <id>` asks for a password, and
//! `files <id>` asks to change `a.txt`.

use std::fmt::Display;
use std::future::{Future, poll_fn, ready};
use std::ops::RangeInclusive;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Poll;
use std::time::Duration;

use evomix_protocol::{
    About, Action, Approval, EditKind, FileEdit, Input, Limits, Question, Refusals, Request,
};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, pipe};
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::attachments::disks::Disks;

use super::{Session, Start, Unread};
use crate::attachments::Files;
use crate::message::Message;
use crate::store::Journal;
use crate::{
    Agent, AgentKind, Choices, Counts, Event, MessageId, Mode, NewSession, Part, SessionId, Setup,
    Step, Store, Version,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

mod answers;
/// The agent of these tests.
mod cases;

struct Lines;

impl Agent for Lines {
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "lines";
    const LOWEST_VERSION: Version = Version::new(1, 0, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = false;
    const LONGEST_TEXT: usize = 2 << 20;
    const TAKES_REASONS: bool = false;
    const MODES: &'static [Mode] = &[];
    const EFFORTS: Option<&'static [&'static str]> = None;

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

    fn choose(&mut self, _choices: &Choices) -> Counts {
        Counts::Already
    }

    fn is_at_work(&self) -> bool {
        false
    }

    fn answer(&mut self, request: &str, answer: &evomix_protocol::Answer) -> Step {
        Step {
            lines: vec![format!("answer {request} {answer:?}")],
            ..Step::default()
        }
    }

    fn receive(&mut self, line: &str) -> Step {
        let event = match line.split_once(' ') {
            None if line == "end" => Event::Waiting,
            Some(("asked", id)) => request_event(id, questions(Vec::new())),
            Some(("secret", id)) => request_event(id, questions(vec![password()])),
            Some(("files", id)) => files_event(id),
            _ => Event::Text(line.to_owned()),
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
    session_with_checks(first, start, Disks::new()).await
}

/// Like [`session_with`], with `checks` as the threads that wait for disks.
async fn session_with_checks(
    first: &str,
    start: impl Future<Output = Result<Start, String>> + Send + 'static,
    checks: Disks,
) -> TestResult<(TempDir, Session)> {
    let folder = tempfile::tempdir()?;
    let store = Store::open(&folder.path().join("sessions.db")).await?;
    let new = NewSession {
        id: SessionId("s".to_owned()),
        agent: AgentKind::Codex,
        folder: folder.path().to_owned(),
        choices: Choices::default(),
        message: MessageId("1".to_owned()),
        text: first.to_owned(),
        attachments: Vec::new(),
    };
    let journal = Journal::create(&store, &new, Vec::new()).await?;
    let setup = Setup {
        folder: new.folder.clone(),
        resume: None,
        choices: Choices::default(),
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
    let session = Session::run(Lines, &setup, start, journal, unread, checks);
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

/// An `Asked` event that offers every way of refusing, about `about`.
fn request_event(id: &str, about: About) -> Event {
    let refusals = Refusals {
        ends_turn: true,
        goes_on: true,
        with_reason: true,
    };
    let request = Request {
        subagent: None,
        call: None,
        reason: None,
        refusals,
        about,
    };
    Event::Asked {
        id: id.to_owned(),
        request: Box::new(request),
    }
}

/// A form with these questions, which the agent asks in one go.
fn questions(list: Vec<Question>) -> About {
    About::Questions {
        server: None,
        message: None,
        questions: list,
    }
}

/// A question for a password. The agent gets the answer, and the store does not keep it.
fn password() -> Question {
    let input = Input::Text {
        secret: true,
        form: None,
        limits: Limits::default(),
        preset: None,
    };
    Question {
        title: None,
        text: "Password?".to_owned(),
        is_needed: true,
        input,
    }
}

/// A request to change files, in which `a.txt` gets one line.
fn files_event(id: &str) -> Event {
    let edit = FileEdit {
        path: "a.txt".to_owned(),
        leads_to: None,
        is_outside: false,
        kind: EditKind::Create,
        difference: "+one\n".to_owned(),
        not_compared: None,
    };
    let approval = Approval {
        action: Action::Files(vec![edit]),
        details: Vec::new(),
        grants: Vec::new(),
        only_subagent: false,
    };
    request_event(id, About::Approval(approval))
}

#[tokio::test]
async fn requests_that_arrive_together_share_one_wait_for_a_disk() -> TestResult {
    let threads = Disks::new();
    let free = u32::try_from(threads.threads.available_permits())?;
    let _busy = threads.threads.clone().acquire_many_owned(free).await?;
    // One write, so that the three lines reach the host in one batch.
    let start = serving(|_incoming, mut outgoing| async move {
        outgoing
            .write_all(b"files a\nfiles b\nfiles c\n")
            .await
            .map_err(reason)?;
        Ok(())
    });
    let began = std::time::Instant::now();
    let (_folder, session) = session_with_checks("hello", ready(Ok(start)), threads).await?;
    let events = all_events(&session).await?;
    let elapsed = began.elapsed();
    let timed_out = "your disk did not answer EvoMix in time";
    let refused = events
        .iter()
        .filter(|event| matches!(event, Event::Failed(text) if text.contains(timed_out)))
        .count();
    assert_eq!(refused, 3, "{events:?}");
    // The requests share the two seconds of their batch. Each one waiting for its own would take six.
    assert!(elapsed < Duration::from_secs(4), "took {elapsed:?}");
    Ok(())
}
