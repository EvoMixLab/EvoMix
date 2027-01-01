use std::mem;

use super::line::{Asked, Outcome, RequestLine, outcome};
use super::{News, ToolStatus};
use crate::{Answer, Why};

/// The tool calls and requests of some events that follow each other.
#[derive(Default)]
pub struct Calls {
    /// The calls that these events began, the latest last, also those that have ended, because a
    /// request can still name them.
    calls: Vec<Call>,
    /// The requests that nobody has answered yet, the latest last.
    open: Vec<OpenRequest>,
    /// What is about something further up, the oldest first, and a request for a call that never
    /// started stays here for good: rule 9 for adapters in issue 14 puts a call's start before any
    /// request about it, so such a request is a fault of the adapter and has no case of its own,
    /// and a row for it would depend on where the parts are cut.
    kept: Vec<Step>,
    /// An agent has gone, and nothing after that is about something further up.
    has_end: bool,
}

struct Call {
    row: u64,
    id: String,
    /// Somebody has refused one of its requests.
    is_refused: bool,
    /// None while it runs.
    end: Option<End>,
}

#[derive(Clone, Copy)]
enum End {
    /// Its agent has gone before it was over.
    Stopped,
    /// `event` is the number of the event with the output.
    Finished { failed: bool, event: u64 },
}

struct OpenRequest {
    id: String,
    /// The row of its tool call, or its own.
    row: u64,
    line: RequestLine,
    asked: Asked,
}

/// What can happen to a tool call or a request that has begun earlier.
pub enum Step {
    /// `event` is the number of the event with the output.
    Finished {
        id: String,
        failed: bool,
        event: u64,
    },
    /// A tool call needs an answer.
    Asked {
        id: String,
        call: String,
        line: RequestLine,
        asked: Asked,
    },
    Answered {
        id: String,
        answer: Answer,
    },
    Withdrawn {
        id: String,
        why: Why,
    },
}

impl Call {
    /// The status of the call while none of its requests is open.
    fn status(&self) -> ToolStatus {
        match self.end {
            None if self.is_refused => ToolStatus::Refused,
            None => ToolStatus::Running,
            Some(End::Stopped) if self.is_refused => ToolStatus::Refused,
            Some(End::Stopped) => ToolStatus::Stopped,
            Some(End::Finished { failed: false, .. }) => ToolStatus::Done,
            Some(End::Finished { failed: true, .. }) if self.is_refused => ToolStatus::Refused,
            Some(End::Finished { failed: true, .. }) => ToolStatus::Failed,
        }
    }

    fn output(&self) -> Option<u64> {
        match self.end {
            Some(End::Finished { event, .. }) => Some(event),
            _ => None,
        }
    }
}

impl Calls {
    pub fn start(&mut self, row: u64, id: String) {
        self.calls.push(Call {
            row,
            id,
            is_refused: false,
            end: None,
        });
    }

    /// Adds a request that is a row of its own.
    pub fn ask(&mut self, id: String, line: RequestLine, asked: Asked) {
        let row = line.number;
        self.open.push(OpenRequest {
            id,
            row,
            line,
            asked,
        });
    }

    /// Tells the news what this changes, or keeps it if it is about something further up.
    pub fn add(&mut self, step: Step, news: &mut News) {
        match self.place(&step) {
            Some(place) => self.apply(place, step, news),
            None if self.has_end => {}
            None => self.kept.push(step),
        }
    }

    /// Where the latest call or request is that this can be about.
    fn place(&self, step: &Step) -> Option<usize> {
        match step {
            Step::Finished { id, .. } => self
                .calls
                .iter()
                .rposition(|call| call.end.is_none() && call.id == *id),
            Step::Asked { call: id, .. } => self.calls.iter().rposition(|call| call.id == *id),
            Step::Answered { id, .. } | Step::Withdrawn { id, .. } => {
                self.open.iter().rposition(|request| request.id == *id)
            }
        }
    }

    fn apply(&mut self, place: usize, step: Step, news: &mut News) {
        match step {
            Step::Finished { failed, event, .. } => {
                self.calls[place].end = Some(End::Finished { failed, event });
                self.show(place, news);
            }
            Step::Asked {
                id, line, asked, ..
            } => {
                let row = self.calls[place].row;
                news.change_line(row, line.clone());
                self.open.push(OpenRequest {
                    id,
                    row,
                    line,
                    asked,
                });
                self.show(place, news);
            }
            Step::Answered { answer, .. } => {
                let request = self.open.remove(place);
                let outcome = outcome(request.asked, answer);
                self.close(request.row, request.line, outcome, news);
            }
            Step::Withdrawn { why, .. } => {
                let request = self.open.remove(place);
                self.close(request.row, request.line, Outcome::Withdrawn(why), news);
            }
        }
    }

    /// Shows the status of a call, which waits while one of its requests is open.
    fn show(&self, place: usize, news: &mut News) {
        let call = &self.calls[place];
        let is_waiting = self.open.iter().any(|request| request.row == call.row);
        let status = if is_waiting {
            ToolStatus::Waiting
        } else {
            call.status()
        };
        news.change_call(call.row, status, call.output());
    }

    fn close(&mut self, row: u64, mut line: RequestLine, outcome: Outcome, news: &mut News) {
        let is_refused = matches!(outcome, Outcome::Refused { .. });
        line.outcome = Some(outcome);
        news.change_line(row, line);
        // A request without a call has a row of its own, and no call has that row.
        let Some(place) = self.calls.iter().rposition(|call| call.row == row) else {
            return;
        };
        self.calls[place].is_refused |= is_refused;
        self.show(place, news);
    }

    /// The agent has gone, and everything that it began is over.
    pub fn stop(&mut self, news: &mut News) {
        self.has_end = true;
        let mut waiting = Vec::new();
        for mut request in mem::take(&mut self.open) {
            request.line.outcome = Some(Outcome::NotAnswered);
            waiting.push(request.row);
            news.change_line(request.row, request.line);
        }
        for mut call in mem::take(&mut self.calls) {
            if call.end.is_none() {
                call.end = Some(End::Stopped);
            } else if !waiting.contains(&call.row) {
                continue;
            }
            news.change_call(call.row, call.status(), call.output());
        }
    }

    /// Goes on from the calls and requests of the events right before these.
    pub fn join(&mut self, mut earlier: Self, news: &mut News) {
        for step in mem::take(&mut self.kept) {
            earlier.add(step, news);
        }
        if self.has_end {
            earlier.stop(news);
        }
        earlier.calls.append(&mut self.calls);
        earlier.open.append(&mut self.open);
        *self = earlier;
    }
}
