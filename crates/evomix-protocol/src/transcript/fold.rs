use std::mem;

use super::calls::Calls;
use super::summary::summary;
use super::{Content, News, Row, ToolStatus};
use crate::{Event, SessionEvent};

/// Goes through events in their order, and collects what they change.
#[derive(Default)]
pub struct Fold {
    news: News,
    pub calls: Calls,
    next_text: NextText,
    is_at_work: bool,
    /// The last row, if it is a problem.
    problem: Option<String>,
}

/// Where the next text goes.
#[derive(Default)]
enum NextText {
    #[default]
    BeginsRow,
    /// To the last answer that is shown already.
    GoesOn,
    /// To the answer at this place of the new rows.
    GoesOnIn(usize),
}

/// Whether a text after this event begins a new answer, instead of going on with the last one.
pub fn ends_answer(event: &Event) -> bool {
    !matches!(
        event,
        Event::Text(_)
            | Event::Message { .. }
            | Event::Ready { .. }
            | Event::ToolFinished { .. }
            | Event::FileChanged { .. }
            | Event::Usage { .. }
            | Event::Asked { .. }
            | Event::Answered { .. }
            | Event::Withdrawn { .. }
    )
}

impl Fold {
    pub fn add(&mut self, SessionEvent { number, event }: SessionEvent) {
        if ends_answer(&event) {
            self.next_text = NextText::BeginsRow;
        }
        match event {
            Event::Message { id, text } => {
                self.is_at_work = true;
                let mark = None;
                self.push(number, Content::Message { id, text, mark });
            }
            Event::Text(piece) => self.text(number, piece),
            Event::ToolStarted { id, tool, input } => {
                self.is_at_work = true;
                self.calls.start(number, id);
                let content = Content::Tool {
                    tool,
                    summary: summary(&input),
                    status: ToolStatus::Running,
                    output: None,
                };
                self.push(number, content);
            }
            Event::ToolFinished { id, failed, .. } => self.result(number, id, failed),
            Event::Failed(reason) => self.problem(number, reason),
            Event::Waiting => self.is_at_work = false,
            Event::Taken { through } => self.news.taken = self.news.taken.max(Some(through)),
            Event::Blocked {
                first,
                through,
                reason,
            } => {
                self.news.taken = self.news.taken.max(Some(through));
                self.news.blocked.push((first, through));
                self.problem(number, reason);
            }
            Event::Stopped => self.gone(number, self.is_at_work.then_some(Content::Stopped)),
            Event::Interrupted => {
                self.gone(number, self.is_at_work.then_some(Content::Interrupted));
            }
            Event::Ended { status, errors } => {
                self.gone(number, Some(Content::Ended { status, errors }));
            }
            Event::Ready { .. } | Event::FileChanged { .. } | Event::Usage { .. } => {}
            Event::Asked { .. } | Event::Answered { .. } | Event::Withdrawn { .. } => {}
        }
    }

    fn problem(&mut self, number: u64, reason: String) {
        if self.problem.as_ref() != Some(&reason) {
            self.push(number, Content::Problem(reason));
        }
    }

    fn push(&mut self, number: u64, content: Content) {
        self.problem = match &content {
            Content::Problem(reason) => Some(reason.clone()),
            _ => None,
        };
        self.news.rows.push(Row { number, content });
    }

    fn text(&mut self, number: u64, piece: String) {
        self.is_at_work = true;
        match self.next_text {
            NextText::BeginsRow if piece.is_empty() => {}
            NextText::BeginsRow => {
                self.next_text = NextText::GoesOnIn(self.news.rows.len());
                self.push(number, Content::Answer(piece));
            }
            NextText::GoesOn => self.news.text.push_str(&piece),
            NextText::GoesOnIn(index) => {
                if let Content::Answer(answer) = &mut self.news.rows[index].content {
                    answer.push_str(&piece);
                }
            }
        }
    }

    fn result(&mut self, number: u64, id: String, failed: bool) {
        let status = if failed {
            ToolStatus::Failed
        } else {
            ToolStatus::Done
        };
        if let Some(row) = self.calls.finish(id, status, number) {
            self.news.end_call(row, status, Some(number));
        }
    }

    /// The agent has gone. That is a row only if somebody can miss it.
    fn gone(&mut self, number: u64, content: Option<Content>) {
        self.is_at_work = false;
        for row in self.calls.stop() {
            self.news.end_call(row, ToolStatus::Stopped, None);
        }
        if let Some(content) = content {
            self.push(number, content);
        }
    }

    /// Hands over what the events so far have changed. It is shown from now on.
    pub fn take_news(&mut self) -> News {
        if matches!(self.next_text, NextText::GoesOnIn(_)) {
            self.next_text = NextText::GoesOn;
        }
        mem::take(&mut self.news)
    }
}
