use std::cell::Cell;
use std::future::ready;
use std::iter::{once, repeat_n};
use std::path::PathBuf;

use evomix_host::MessageId;

use super::*;
use crate::rows::RowKind;

const PAGE: usize = 1_000;

/// A stored session, which gives at most 1,000 events at once.
struct Stored {
    events: Vec<SessionEvent>,
    reads: Cell<usize>,
    /// Which read fails.
    failing: Cell<Option<usize>>,
}

impl Stored {
    fn new(events: impl IntoIterator<Item = Event>) -> Self {
        let events = events.into_iter().zip(1..);
        Self {
            events: events
                .map(|(event, number)| SessionEvent { number, event })
                .collect(),
            reads: Cell::new(0),
            failing: Cell::new(None),
        }
    }

    fn before(&self, number: u64) -> Result<Vec<SessionEvent>, StoreError> {
        self.reads.set(self.reads.get() + 1);
        if self.failing.get() == Some(self.reads.get()) {
            return Err(failure());
        }
        let earlier = self.events.iter().filter(|event| event.number < number);
        let earlier: Vec<_> = earlier.cloned().collect();
        Ok(earlier[earlier.len().saturating_sub(PAGE)..].to_vec())
    }
}

fn failure() -> StoreError {
    StoreError::Failed {
        path: PathBuf::from("sessions.db"),
        reason: "disk I/O error".to_owned(),
    }
}

fn message(text: &str) -> Event {
    Event::Message {
        id: MessageId(text.to_owned()),
        text: text.to_owned(),
    }
}

fn piece(text: &str) -> Event {
    Event::Text(text.to_owned())
}

/// A text, a tool call and its result, again and again.
fn steps(count: usize) -> impl Iterator<Item = Event> {
    (0..count).flat_map(|step| {
        let id = step.to_string();
        let started = Event::ToolStarted {
            id: id.clone(),
            tool: "shell".to_owned(),
            input: format!("step {step}"),
        };
        let finished = Event::ToolFinished {
            id,
            output: "done".to_owned(),
            failed: false,
        };
        [piece("next"), started, finished]
    })
}

fn talk() -> impl Iterator<Item = Event> {
    [message("say x"), piece("x"), Event::Waiting].into_iter()
}

/// An answer that comes in many pieces of two bytes.
fn long_talk(pieces: usize) -> impl Iterator<Item = Event> {
    once(message("write"))
        .chain(repeat_n(piece("x "), pieces))
        .chain(once(Event::Waiting))
}

#[tokio::test]
async fn opening_reads_only_the_end() {
    let stored = Stored::new([message("work")].into_iter().chain(steps(3_333)));
    let reader = Reader::default();
    let read = |number| ready(stored.before(number));

    let part = reader.earlier(read).await;
    assert_eq!(stored.reads.get(), 1);
    assert!(part.more);
    assert!(part.rows[0].number > 9_000.0, "{:?}", part.rows[0]);

    let mut rows = part.rows;
    let mut more = part.more;
    while more {
        let part = reader.earlier(read).await;
        rows.splice(0..0, part.rows);
        more = part.more;
    }
    assert_eq!(rows.len(), 1 + 2 * 3_333);
    assert!(rows.is_sorted_by(|one, next| one.number < next.number));
    // Nothing is left, so nothing is read.
    let reads = stored.reads.get();
    assert_eq!(reader.earlier(read).await.rows, []);
    assert_eq!(stored.reads.get(), reads);
}

#[tokio::test]
async fn the_first_part_fills_the_window() {
    let talks = (0..40).flat_map(|_| talk());
    let stored = Stored::new(talks.chain(long_talk(3_000)));

    let part = Reader::default()
        .earlier(|number| ready(stored.before(number)))
        .await;

    assert!(part.rows.len() >= FEW_ROWS, "{} rows", part.rows.len());
    assert_eq!(part.rows.last().map(|row| row.text.len()), Some(6_000));
}

#[tokio::test]
async fn few_rows_are_enough_after_many_events() {
    let stored = Stored::new((0..20).flat_map(|_| long_talk(1_200)));

    let part = Reader::default()
        .earlier(|number| ready(stored.before(number)))
        .await;

    assert_eq!(stored.reads.get(), 10);
    assert!(part.more);
    assert!(
        (10..FEW_ROWS).contains(&part.rows.len()),
        "{} rows",
        part.rows.len()
    );
}

#[tokio::test]
async fn the_beginning_of_a_very_long_answer_is_found() {
    let stored = Stored::new(talk().chain(long_talk(12_000)));

    let part = Reader::default()
        .earlier(|number| ready(stored.before(number)))
        .await;

    let kinds: Vec<_> = part
        .rows
        .iter()
        .map(|row| (row.kind, row.text.len()))
        .collect();
    let [.., (RowKind::Message, 5), (RowKind::Answer, 24_000)] = kinds[..] else {
        panic!("{kinds:?}");
    };
}

#[tokio::test]
async fn a_read_that_fails_loses_no_row() {
    let talks = (0..5).flat_map(|_| talk());
    let stored = Stored::new(talks.chain(long_talk(1_500)).chain(talk()));
    let reader = Reader::default();
    let read = |number| ready(stored.before(number));
    stored.failing.set(Some(2));

    let part = reader.earlier(read).await;
    assert_eq!(part.rows.len(), 2);
    assert!(part.more);
    assert_eq!(
        part.problem.map(|problem| problem.code),
        Some(ProblemCode::Database)
    );

    let part = reader.earlier(read).await;
    assert_eq!(
        (part.rows.len(), part.more, part.problem),
        (12, false, None)
    );
}

#[tokio::test]
async fn news_begin_after_the_first_part() {
    let mut stored = Stored::new(talk());
    let reader = Reader::default();
    reader.earlier(|number| ready(stored.before(number))).await;
    let usage = Event::Usage {
        input_tokens: 1,
        output_tokens: 1,
    };
    let begin = stored.events.len() as u64;
    for (event, number) in [usage, message("more"), piece("y")]
        .into_iter()
        .zip(begin + 1..)
    {
        stored.events.push(SessionEvent { number, event });
    }

    // One event at a time. The first of them changes nothing.
    let next = |number: u64| ready(Ok(vec![stored.events[number as usize].clone()]));
    let told = [reader.later(next).await, reader.later(next).await];

    let texts = told.map(|news| {
        news.map(|news| {
            news.rows
                .into_iter()
                .map(|row| row.text)
                .collect::<Vec<_>>()
        })
    });
    assert_eq!(
        texts,
        [Ok(vec!["more".to_owned()]), Ok(vec!["y".to_owned()])]
    );
    assert_eq!(
        reader.later(|_| ready(Err(failure()))).await,
        Err(failure())
    );
}

#[test]
fn only_a_long_text_has_a_gap() {
    let short = "x".repeat(2 * SHOWN);
    assert_eq!(cut(short.clone(), false).text, short);

    let long = "ä".repeat(100_000);
    let cut_text = cut(long.clone(), false);
    assert_eq!(cut_text.text.len(), SHOWN);
    assert_eq!(cut_text.end.len(), SHOWN);
    assert_eq!(cut_text.missing, 200_000.0 - 2.0 * SHOWN as f64);
    // The gap begins and ends between two characters.
    let odd = cut(format!("x{long}"), false);
    assert_eq!((odd.text.len(), odd.end.len()), (SHOWN - 1, SHOWN));
    assert_eq!(cut(long.clone(), true).text, long);
}

#[test]
fn empty_lines_at_the_end_are_only_in_the_whole_text() {
    assert_eq!(cut("ok\n\n".to_owned(), false).text, "ok");
    assert_eq!(cut("ok\n\n".to_owned(), true).text, "ok\n\n");
}
