//! Kills a program while it stores a session, at one point after another, and reads what is left.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use evomix_host::{Event, MessageId, SessionEvent, SessionId, Store};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::time::{sleep, timeout};

use crate::TestResult;
use crate::app::app;
use crate::support::{compared, database, in_time, ready, said, start_in, stored};

/// Where the program that is killed keeps its database.
const DATA: &str = "EVOMIX_TEST_DATA";

/// How many pieces the agent writes for each message.
const PIECES: u64 = 100;

/// Sends one message after the other, and reports on its output what it has been told is stored.
#[tokio::test]
#[ignore = "runs until it is killed"]
async fn an_app_that_writes() -> TestResult {
    let data = std::env::var_os(DATA).ok_or("there is no folder for the database")?;
    let store = database(data.as_ref()).await?;
    let session = start_in(&store, None).await?;
    println!("\nsession {}", session.id().0);
    let reader = session.clone();
    tokio::spawn(async move {
        let mut number = 0;
        while let Ok(events) = reader.events_after(number).await
            && !events.is_empty()
        {
            for event in events {
                number = event.number;
                let event = serde_json::to_string(&event).unwrap_or_else(|error| error.to_string());
                println!("read {event}");
            }
        }
    });
    let mut message = 0;
    loop {
        message += 1;
        let id = MessageId(format!("m{message}"));
        let number = session.send(id, &format!("count {message}")).await?;
        let number = number.ok_or("the run is over")?;
        println!("sent {message} {number}");
    }
}

/// What the program reported before it was killed.
#[derive(Default)]
struct Report {
    session: Option<SessionId>,
    read: Vec<SessionEvent>,
    /// The number of each acknowledged message, in the order of sending.
    sent: Vec<u64>,
}

impl Report {
    fn add(&mut self, line: &str) -> TestResult {
        if let Some(id) = line.strip_prefix("session ") {
            self.session = Some(SessionId(id.to_owned()));
        } else if let Some(event) = line.strip_prefix("read ") {
            self.read.push(serde_json::from_str(event)?);
        } else if let Some(sent) = line.strip_prefix("sent ") {
            let number = sent.split(' ').nth(1).ok_or("there is no number")?;
            self.sent.push(number.parse()?);
        }
        Ok(())
    }

    fn lines(&self) -> usize {
        self.read.len() + self.sent.len()
    }
}

/// Runs the program until it has reported this much, waits a little longer, and kills it.
async fn killed_after(data: &Path, lines: usize, wait: Duration) -> TestResult<Report> {
    let mut program = app(&std::env::current_exe()?, "kill::an_app_that_writes")
        .env(DATA, data)
        .stdout(Stdio::piped())
        .spawn()?;
    let output = program.stdout.take().ok_or("the program has no output")?;
    let mut output = BufReader::new(output).lines();
    let mut report = Report::default();
    while report.lines() < lines {
        let line = in_time(output.next_line()).await??;
        report.add(&line.ok_or("the program has ended")?)?;
    }
    sleep(wait).await;
    program.kill().await?;
    // What it wrote before it died is still in the pipe, whose other end another test may hold open.
    while let Ok(Ok(Some(line))) = timeout(Duration::from_secs(1), output.next_line()).await {
        report.add(&line)?;
    }
    Ok(report)
}

/// What the agent writes for one message after the other.
fn answers() -> impl Iterator<Item = String> {
    let answer = |message: u64| (1..=PIECES).map(move |piece| format!("{message} {piece}"));
    (1..).flat_map(answer)
}

/// Nothing is lost, repeated or out of order, and the history says once that it was cut off.
fn assert_whole(events: &[SessionEvent]) {
    let numbers = events.iter().map(|event| event.number);
    assert!(numbers.eq(1..=events.len() as u64), "{events:?}");
    let [first, before @ .., last] = events else {
        panic!("the session has no message: {events:?}");
    };
    assert_eq!(compared(first.clone()), said("nothing"));
    assert_eq!(last.event, Event::Interrupted);
    let (mut messages, mut starts) = (0, 0);
    let mut texts = Vec::new();
    for SessionEvent { number, event } in before {
        match event {
            Event::Message { id, text, .. } => {
                messages += 1;
                assert_eq!(id.0, format!("m{messages}"));
                assert_eq!(text, &format!("count {messages}"));
            }
            Event::Text(text) => {
                texts.push(text.clone());
                let needed = (texts.len() as u64).div_ceil(PIECES);
                assert!(needed <= messages, "{text} came before its message");
            }
            Event::Taken { through } => assert!(through < number, "{through} at {number}"),
            Event::Waiting => assert_eq!(texts.len() as u64, messages * PIECES, "at {number}"),
            other => {
                assert_eq!(other, &ready("hello"));
                starts += 1;
            }
        }
    }
    assert!(starts <= 1, "{events:?}");
    assert_eq!(texts, answers().take(texts.len()).collect::<Vec<_>>());
}

/// Everything that the program was told is stored.
fn assert_holds(events: &[SessionEvent], report: &Report) {
    for read in &report.read {
        assert_eq!(events.get(read.number as usize - 1), Some(read));
    }
    for (message, number) in (1..).zip(&report.sent) {
        let stored = events.get(*number as usize - 1).map(|event| &event.event);
        let Some(Event::Message { id, .. }) = stored else {
            panic!("message {message} is not at {number}: {stored:?}");
        };
        assert_eq!(id.0, format!("m{message}"));
    }
}

/// Reads the sessions after a kill. Those of earlier kills must not have changed.
async fn check(
    store: &Store,
    report: &Report,
    earlier: &mut Vec<(SessionId, Vec<SessionEvent>)>,
) -> TestResult {
    let sessions = store.sessions_after(0).await.sessions;
    let reported = report.session.as_ref();
    let is_there = |id: &SessionId| sessions.iter().any(|session| session.id == *id);
    assert!(
        reported.is_none_or(is_there),
        "the reported session is gone"
    );
    for (index, session) in sessions.iter().enumerate() {
        let events = stored(store, &session.id).await?;
        assert_whole(&events);
        if report.session.as_ref() == Some(&session.id) {
            assert_holds(&events, report);
        }
        match earlier.get(index) {
            Some((id, before)) => assert_eq!((id, before), (&session.id, &events)),
            None => earlier.push((session.id.clone(), events)),
        }
    }
    assert!(sessions.len() >= earlier.len(), "a session is gone");
    Ok(())
}

#[tokio::test]
async fn killing_the_app_while_it_stores_loses_nothing() -> TestResult {
    let data = tempfile::tempdir()?;
    let mut earlier = Vec::new();
    // Before anything is reported, the database and the session are still being made.
    let points = [0, 0, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377, 610];
    for (round, lines) in (0..48).zip(points.into_iter().cycle()) {
        // Different waits, so that the kills fall in different parts of a write.
        let mut wait = Duration::from_micros(round * 7919 % 6000);
        if lines == 0 {
            wait *= 10;
        }
        let report = killed_after(data.path(), lines, wait).await?;
        check(&database(data.path()).await?, &report, &mut earlier).await?;
    }
    let events: usize = earlier.iter().map(|(_, events)| events.len()).sum();
    assert!(earlier.len() >= 36 && events > 3000, "{events} events");
    Ok(())
}
