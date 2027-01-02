//! What a conversation shows: the events of a session as rows.

mod calls;
mod fold;
mod line;
mod part;
mod summary;

use self::fold::Fold;
pub use self::fold::ends_answer;
pub use self::line::{Outcome, Reply, RequestLine, Topic};
use self::part::beginning;
use crate::{Attachment, MessageId, SessionEvent};

/// One row of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The number of its first event, which never changes.
    pub number: u64,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// From a person. It has no mark once the agent has taken it.
    Message {
        id: MessageId,
        text: String,
        attachments: Vec<Attachment>,
        mark: Option<Mark>,
    },
    Answer(String),
    /// `summary` is one line about the input, and `output` the number of the event with the output.
    Tool {
        tool: String,
        summary: String,
        status: ToolStatus,
        output: Option<u64>,
        requests: Vec<RequestLine>,
    },
    /// A request that belongs to no tool call.
    Request(RequestLine),
    Problem(String),
    Stopped,
    Ended {
        status: String,
        errors: String,
    },
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// The agent has not taken the message yet.
    Waiting,
    /// A hook has blocked the message, so no agent ever gets it.
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    /// Somebody has to answer one of its requests.
    Waiting,
    Done,
    Failed,
    Refused,
    /// Its agent has gone before it was done.
    Stopped,
}

/// What new events change, in the order of these fields.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct News {
    /// Goes on with the last answer, also if messages came after it.
    pub text: String,
    /// The messages up to this number do not wait any more.
    pub taken: Option<u64>,
    /// The first and the last of the messages that a hook has blocked together.
    pub blocked: Vec<(u64, u64)>,
    /// Tool calls that have changed: their row, their status, and the event with the output. Of
    /// several about the same row, the last one counts.
    pub tools: Vec<(u64, ToolStatus, Option<u64>)>,
    /// Lines for the rows with these numbers, each in place of an earlier one about its request.
    pub requests: Vec<(u64, RequestLine)>,
    /// New rows at the end.
    pub rows: Vec<Row>,
}

/// Turns the events of a session into rows. It starts at the end of the session, reads towards its
/// beginning, and follows what is new. The rows do not depend on the size and order of these steps.
#[derive(Default)]
pub struct Transcript {
    /// Events of a row that may have begun before them.
    incomplete: Vec<SessionEvent>,
    /// What the events of all rows have left behind. None until the beginning of a row was found.
    known: Option<Fold>,
    taken: Option<u64>,
    /// The first and the last of the messages that a hook has blocked together.
    blocked: Vec<(u64, u64)>,
}

impl Transcript {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the events right before those it knows, the oldest first. Returns the rows whose
    /// beginning is known now, which later events can still change. Keeps the events of a row that
    /// began earlier until the next call. The first event of the session is always a beginning.
    pub fn earlier(&mut self, mut events: Vec<SessionEvent>) -> Vec<Row> {
        events.append(&mut self.incomplete);
        let part = events.split_off(beginning(&events));
        self.incomplete = events;
        if part.is_empty() {
            return Vec::new();
        }
        let mut fold = Fold::default();
        part.into_iter().for_each(|event| fold.add(event));
        let mut news = self.news(&mut fold);
        match &mut self.known {
            Some(known) => known.calls.join(fold.calls, &mut news),
            None => self.known = Some(fold),
        }
        news.rows
    }

    /// Takes the events right after those it knows.
    pub fn later(&mut self, events: Vec<SessionEvent>) -> News {
        let Some(mut known) = self.known.take() else {
            self.incomplete.extend(events);
            let rows = self.earlier(Vec::new());
            return News {
                rows,
                ..News::default()
            };
        };
        events.into_iter().for_each(|event| known.add(event));
        let news = self.news(&mut known);
        self.known = Some(known);
        news
    }

    /// The news of these events. The marks of their messages depend on every event so far.
    fn news(&mut self, fold: &mut Fold) -> News {
        let mut news = fold.take_news();
        self.taken = self.taken.max(news.taken);
        self.blocked.extend(&news.blocked);
        for row in &mut news.rows {
            if let Content::Message { mark, .. } = &mut row.content {
                *mark = self.mark(row.number);
            }
        }
        news
    }

    fn mark(&self, message: u64) -> Option<Mark> {
        let mut blocked = self.blocked.iter();
        if blocked.any(|(first, through)| (*first..=*through).contains(&message)) {
            return Some(Mark::Blocked);
        }
        (Some(message) > self.taken).then_some(Mark::Waiting)
    }
}

impl News {
    /// What the new row with this number shows. Without one, the row is shown already.
    fn new_row(&mut self, number: u64) -> Option<&mut Content> {
        let place = self.rows.binary_search_by_key(&number, |row| row.number);
        Some(&mut self.rows[place.ok()?].content)
    }

    fn change_call(&mut self, row: u64, now: ToolStatus, event: Option<u64>) {
        match self.new_row(row) {
            Some(Content::Tool { status, output, .. }) => (*status, *output) = (now, event),
            _ => self.tools.push((row, now, event)),
        }
    }

    fn change_line(&mut self, row: u64, line: RequestLine) {
        match self.new_row(row) {
            Some(Content::Request(shown)) => *shown = line,
            Some(Content::Tool { requests, .. }) => {
                let mut shown = requests.iter_mut();
                match shown.find(|shown| shown.number == line.number) {
                    Some(shown) => *shown = line,
                    None => requests.push(line),
                }
            }
            _ => self.requests.push((row, line)),
        }
    }
}
