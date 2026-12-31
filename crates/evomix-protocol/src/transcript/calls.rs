use std::mem;

use super::line::{Asked, Outcome, RequestLine, outcome};
use super::{News, ToolStatus};
use crate::{Answer, Why};

/// The tool calls and requests of some events that follow each other.
#[derive(Default)]
pub struct Calls {
    /// The calls that still run, the latest last.
    running: Vec<Call>,
    /// The requests that nobody has answered yet, the latest last.
    open: Vec<OpenRequest>,
    /// What is about something further up, the oldest first.
    kept: Vec<Step>,
    /// An agent has gone, and nothing after that is about something further up.
    has_end: bool,
}

struct Call {
    row: u64,
    id: String,
    /// Somebody has refused one of its requests.
    is_refused: bool,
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

impl Calls {
    pub fn start(&mut self, row: u64, id: String) {
        let is_refused = false;
        self.running.push(Call {
            row,
            id,
            is_refused,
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
            Step::Finished { id, .. } | Step::Asked { call: id, .. } => {
                self.running.iter().rposition(|call| call.id == *id)
            }
            Step::Answered { id, .. } | Step::Withdrawn { id, .. } => {
                self.open.iter().rposition(|request| request.id == *id)
            }
        }
    }

    fn apply(&mut self, place: usize, step: Step, news: &mut News) {
        match step {
            Step::Finished { failed, event, .. } => {
                let call = self.running.remove(place);
                let status = match (failed, call.is_refused) {
                    (false, _) => ToolStatus::Done,
                    (true, false) => ToolStatus::Failed,
                    (true, true) => ToolStatus::Refused,
                };
                news.change_call(call.row, status, Some(event));
            }
            Step::Asked {
                id, line, asked, ..
            } => {
                let row = self.running[place].row;
                news.change_line(row, line.clone());
                news.change_call(row, ToolStatus::Waiting, None);
                self.open.push(OpenRequest {
                    id,
                    row,
                    line,
                    asked,
                });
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

    fn close(&mut self, row: u64, mut line: RequestLine, outcome: Outcome, news: &mut News) {
        let is_refused = matches!(outcome, Outcome::Refused { .. });
        line.outcome = Some(outcome);
        news.change_line(row, line);
        // The call can be over already, and then keeps its state.
        let Some(call) = self.running.iter_mut().find(|call| call.row == row) else {
            return;
        };
        call.is_refused |= is_refused;
        let status = if self.open.iter().any(|request| request.row == row) {
            ToolStatus::Waiting
        } else if call.is_refused {
            ToolStatus::Refused
        } else {
            ToolStatus::Running
        };
        news.change_call(row, status, None);
    }

    /// The agent has gone, and everything that it began is over.
    pub fn stop(&mut self, news: &mut News) {
        self.has_end = true;
        for call in mem::take(&mut self.running) {
            let status = if call.is_refused {
                ToolStatus::Refused
            } else {
                ToolStatus::Stopped
            };
            news.change_call(call.row, status, None);
        }
        for mut request in mem::take(&mut self.open) {
            request.line.outcome = Some(Outcome::NotAnswered);
            news.change_line(request.row, request.line);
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
        earlier.running.append(&mut self.running);
        earlier.open.append(&mut self.open);
        *self = earlier;
    }
}
