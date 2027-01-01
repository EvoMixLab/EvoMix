//! Made-up sessions show the same when they are read at once, in parts, and while they go on.

use std::collections::HashSet;
use std::mem::{self, discriminant};
use std::path::PathBuf;
use std::slice;

use evomix_protocol::{Content, Event, Row, SessionEvent, Transcript};
use fastrand::Rng;

use crate::support::{
    Asker, allowed, asked, blocked, ended, failed, finished, message, numbered, refused, replied,
    show, started, text, withdrawn,
};

/// A session in which an agent does what agents can do.
struct MadeUp {
    random: Rng,
    events: Vec<Event>,
    /// The identifiers of the tool calls without a result.
    running: Vec<String>,
    /// The identifiers of the tool calls that are over, which a request can still name.
    finished: Vec<String>,
    /// The identifiers of the open requests, and who asks.
    requests: Vec<(&'static str, Asker)>,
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
            finished: Vec::new(),
            requests: Vec::new(),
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
        let event = match self.random.u8(..130) {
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
            100..118 => return self.ask(),
            118.. => return self.answer(),
            84..89 => match (self.open.take(), self.random.u8(..12)) {
                (Some((first, through)), 0) => blocked(first, through, "x"),
                // An agent that starts fresh gets the older messages with it.
                (Some((_, through)), 1) => blocked(1, through, "x"),
                (Some((_, through)), _) => Event::Taken { through },
                (None, _) => return,
            },
            89..94 => return self.end_the_turn(),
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
        self.finished.push(id.clone());
        finished(&id, self.random.bool())
    }

    /// Only a subagent can still wait for an answer after the turn has ended.
    fn end_the_turn(&mut self) {
        let (subagents, over): (Vec<_>, Vec<_>) = mem::take(&mut self.requests)
            .into_iter()
            .partition(|(_, asker)| *asker == Asker::Subagent);
        self.requests = subagents;
        self.events.extend(over.iter().map(|(id, _)| withdrawn(id)));
        self.events.push(Event::Waiting);
    }

    /// Asks for a tool call that runs or is over, or for none.
    fn ask(&mut self) {
        let id = ["r", "s", "q", "p"][self.random.usize(..4)];
        if let Some(place) = self.requests.iter().position(|(open, _)| *open == id) {
            self.requests.remove(place);
            self.events.push(withdrawn(id));
        }
        let calls: Vec<String> = self.running.iter().chain(&self.finished).cloned().collect();
        let call = self.random.choice(&calls);
        let call = call.filter(|_| self.random.u8(..5) < 3);
        let askers = [
            Asker::Agent,
            Asker::Agent,
            Asker::Subagent,
            Asker::Server,
            Asker::Form,
            Asker::McpTool,
        ];
        let asker = askers[self.random.usize(..askers.len())];
        self.events.push(asked(id, call.map(String::as_str), asker));
        self.requests.push((id, asker));
    }

    fn answer(&mut self) {
        if self.requests.is_empty() {
            return;
        }
        let place = self.random.usize(..self.requests.len());
        let (id, asker) = self.requests.remove(place);
        let kind = self.random.u8(..4);
        self.events.push(match kind {
            0 => withdrawn(id),
            1 | 2 => refused(id),
            3 if asker == Asker::Form => replied(id),
            _ => allowed(id),
        });
        // One of these refusals ends the turn.
        if kind == 1 && asker == Asker::Agent {
            self.end_the_turn();
        }
    }

    fn end(&mut self) -> Event {
        self.has_agent = false;
        self.running.clear();
        self.finished.clear();
        self.requests.clear();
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
    let mut states_of_tools = HashSet::new();
    let mut ends_of_requests = HashSet::new();
    for seed in 0..10_000 {
        let events = numbered(1, &MadeUp::session(seed));
        let expected = Transcript::default().earlier(events.clone());

        let rows = read_in_parts(&mut Rng::with_seed(seed), &events);

        assert_eq!(rows, expected, "session {seed}: {events:#?}");
        kinds.extend(rows.iter().map(|row| discriminant(&row.content)));
        for row in &rows {
            let lines = match &row.content {
                Content::Tool {
                    status, requests, ..
                } => {
                    states_of_tools.insert(discriminant(status));
                    requests.as_slice()
                }
                Content::Request(line) => slice::from_ref(line),
                _ => &[],
            };
            let is_row = matches!(row.content, Content::Request(_));
            let ends = lines
                .iter()
                .map(|line| line.outcome.as_ref().map(discriminant));
            ends_of_requests.extend(ends.map(|end| (is_row, end)));
        }
    }
    // Each outcome, and an open request, for a row and for a tool call.
    assert_eq!(
        (kinds.len(), states_of_tools.len(), ends_of_requests.len()),
        (8, 6, 2 * 6),
        "some case is missing"
    );
}
