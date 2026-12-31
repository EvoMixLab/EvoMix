//! Made-up sessions show the same when they are read at once, in parts, and while they go on.

use std::collections::HashSet;
use std::mem::discriminant;
use std::path::PathBuf;

use evomix_protocol::{Content, Event, Row, SessionEvent, Transcript};
use fastrand::Rng;

use crate::support::{blocked, ended, failed, finished, message, numbered, show, started, text};

/// A session in which an agent does what agents can do.
struct MadeUp {
    random: Rng,
    events: Vec<Event>,
    /// The identifiers of the tool calls without a result.
    running: Vec<String>,
    /// The first and the last message that the agent has not taken.
    open: Option<(u64, u64)>,
    has_agent: bool,
}

impl MadeUp {
    fn session(seed: u64) -> Vec<Event> {
        let mut made_up = Self {
            random: Rng::with_seed(seed),
            events: Vec::new(),
            running: Vec::new(),
            open: None,
            has_agent: false,
        };
        made_up.say();
        for _ in 0..made_up.random.usize(..80) {
            if made_up.has_agent {
                made_up.work();
            } else {
                made_up.wait_for_an_agent();
            }
        }
        made_up.events
    }

    fn number(&self) -> u64 {
        self.events.len() as u64 + 1
    }

    fn say(&mut self) {
        let number = self.number();
        let first = self.open.map_or(number, |(first, _)| first);
        self.open = Some((first, number));
        self.events.push(message(&format!("m{number}")));
    }

    fn wait_for_an_agent(&mut self) {
        match self.random.u8(..10) {
            0..3 => self.say(),
            3..5 => {
                let reason = if self.random.bool() { "x" } else { "y" };
                self.events.extend([failed(reason), Event::Waiting]);
            }
            _ => {
                self.has_agent = true;
                let session = "s1".to_owned();
                self.events.push(Event::Ready { session });
            }
        }
    }

    fn work(&mut self) {
        let event = match self.random.u8(..100) {
            0..5 => text(""),
            5..45 => text(&format!("{},", self.number())),
            45..57 => self.start_a_tool(),
            57..70 => self.finish_a_tool(),
            70..73 => Event::Usage {
                input_tokens: 12,
                output_tokens: 3,
            },
            73..76 => Event::FileChanged {
                path: PathBuf::from("/work/notes"),
            },
            76..84 => return self.say(),
            84..89 => match (self.open.take(), self.random.u8(..12)) {
                (Some((first, through)), 0) => blocked(first, through, "x"),
                // An agent that starts fresh gets the older messages with it.
                (Some((_, through)), 1) => blocked(1, through, "x"),
                (Some((_, through)), _) => Event::Taken { through },
                (None, _) => return,
            },
            89..94 => Event::Waiting,
            94..97 => failed(if self.random.bool() { "x" } else { "y" }),
            _ => self.end(),
        };
        self.events.push(event);
    }

    /// Agents use some identifiers again, but not for two calls at the same time.
    fn start_a_tool(&mut self) -> Event {
        let id = match self.random.bool() {
            true => format!("again{}", self.random.u8(..3)),
            false => format!("t{}", self.number()),
        };
        if self.running.contains(&id) {
            return Event::Waiting;
        }
        self.running.push(id.clone());
        started(&id, &id)
    }

    /// Some results have no call, such as those that come after an agent was started again.
    fn finish_a_tool(&mut self) -> Event {
        let id = match self.random.usize(..=self.running.len()) {
            index if index < self.running.len() => self.running.remove(index),
            _ => format!("again{}", self.random.u8(..3)),
        };
        self.running.retain(|running| *running != id);
        finished(&id, self.random.bool())
    }

    fn end(&mut self) -> Event {
        self.has_agent = false;
        self.running.clear();
        match self.random.u8(..3) {
            0 => Event::Stopped,
            1 => Event::Interrupted,
            _ => ended(),
        }
    }
}

/// Begins somewhere in the session. Then it reads towards the beginning and follows the end, in
/// steps of any size and in any order.
fn read_in_parts(random: &mut Rng, events: &[SessionEvent]) -> Vec<Row> {
    let mut transcript = Transcript::default();
    let mut rows = Vec::new();
    let mut first = random.usize(..=events.len());
    let mut end = first;
    while first > 0 || end < events.len() {
        let step = random.usize(1..=20);
        if first > 0 && (end == events.len() || random.bool()) {
            let start = first.saturating_sub(step);
            let mut part = transcript.earlier(events[start..first].to_vec());
            part.append(&mut rows);
            rows = part;
            first = start;
        } else {
            let next = events.len().min(end + step);
            show(&mut rows, transcript.later(events[end..next].to_vec()));
            end = next;
        }
    }
    rows
}

#[test]
fn the_order_of_reading_does_not_matter() {
    let mut kinds = HashSet::new();
    let mut ends_of_tools = HashSet::new();
    for seed in 0..10_000 {
        let events = numbered(1, &MadeUp::session(seed));
        let expected = Transcript::default().earlier(events.clone());

        let rows = read_in_parts(&mut Rng::with_seed(seed), &events);

        assert_eq!(rows, expected, "session {seed}: {events:#?}");
        kinds.extend(rows.iter().map(|row| discriminant(&row.content)));
        ends_of_tools.extend(rows.iter().filter_map(|row| match row.content {
            Content::Tool { status, .. } => Some(discriminant(&status)),
            _ => None,
        }));
    }
    assert_eq!(
        (kinds.len(), ends_of_tools.len()),
        (7, 4),
        "some case is missing"
    );
}
