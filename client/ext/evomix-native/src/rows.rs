//! What a conversation shows, for TypeScript. Objects cannot be unions there, so a row has every field.

#[cfg(test)]
mod tests;

use evomix_protocol::{self as protocol, Content};
use nsh_core::prelude::*;

use crate::attachment::Attachment;
use crate::problem::Problem;
use crate::request_line::RequestLine;

/// One row of a conversation.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Row {
    /// The number of its first event, which never changes.
    pub number: f64,
    /// What it shows.
    pub kind: RowKind,
    /// What was said or went wrong, the line about a tool's input, or the last errors of an agent that
    /// has ended.
    pub text: String,
    /// The identifier of a message.
    #[prop(nullable)]
    pub message: Option<String>,
    /// Why the agent does not have a message.
    #[prop(nullable)]
    pub mark: Option<Mark>,
    /// The name of a tool.
    #[prop(nullable)]
    pub tool: Option<String>,
    /// How far a tool is.
    #[prop(nullable)]
    pub status: Option<ToolStatus>,
    /// The event with the output of a tool.
    #[prop(nullable)]
    pub output: Option<f64>,
    /// How an agent has ended, such as "exit status: 3".
    #[prop(nullable)]
    pub exit: Option<String>,
    /// The requests of a tool, or the one that this row is.
    pub requests: Vec<RequestLine>,
    /// The files and pictures of a message, in the order they were added. Other rows have none.
    pub attachments: Vec<Attachment>,
}

/// What a row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum RowKind {
    /// A message of the person.
    Message,
    /// What the agent says.
    Answer,
    /// A tool that the agent uses.
    Tool,
    /// A request that belongs to no tool.
    Request,
    /// Something went wrong, and the session goes on.
    Problem,
    /// Somebody has stopped the agent.
    Stopped,
    /// The agent has ended by itself.
    Ended,
    /// EvoMix has ended while the agent was at work.
    Interrupted,
}

/// Why the agent does not have a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum Mark {
    /// The agent has not taken it yet.
    Waiting,
    /// A hook has blocked it, so no agent ever gets it.
    Blocked,
}

/// How far a tool is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum ToolStatus {
    /// It is not done yet.
    Running,
    /// Somebody has to answer one of its requests.
    Waiting,
    /// It has done its work.
    Done,
    /// It has failed.
    Failed,
    /// Somebody has refused one of its requests.
    Refused,
    /// Its agent has gone before it was done.
    Stopped,
}

/// Earlier rows of a conversation.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Part {
    /// The oldest first.
    pub rows: Vec<Row>,
    /// Whether there are rows before these.
    pub more: bool,
    /// Why not all of them could be read.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

/// What new events change, in the order of these fields.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct News {
    /// Goes on with the last answer, also if messages came after it.
    pub text: String,
    /// The messages up to this number do not wait any more.
    #[prop(nullable)]
    pub taken: Option<f64>,
    /// What hooks have blocked.
    pub blocked: Vec<Blocked>,
    /// Tool calls that have changed.
    pub tools: Vec<ToolNews>,
    /// Requests that have changed, or have come to a tool.
    pub requests: Vec<RequestNews>,
    /// New rows at the end.
    pub rows: Vec<Row>,
    /// Events cannot be read, or could not be stored. Nothing comes after it.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

/// Messages that a hook has blocked together, by their numbers.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Blocked {
    /// The first of them.
    pub first: f64,
    /// The last of them.
    pub through: f64,
}

/// A tool call that has changed.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct ToolNews {
    /// The number of its row.
    pub row: f64,
    /// How far it is now.
    pub status: ToolStatus,
    /// The event with its output.
    #[prop(nullable)]
    pub output: Option<f64>,
}

/// A line for a row, in place of an earlier one about the same request.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct RequestNews {
    /// The number of the row.
    pub row: f64,
    /// What it says now.
    pub line: RequestLine,
}

/// The input or output of a tool. A long one can have a gap.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct ToolText {
    /// All of it, or what comes before the gap.
    pub text: String,
    /// What comes after the gap.
    pub end: String,
    /// The length of the gap in bytes, or 0.
    pub missing: f64,
    /// Why it cannot be read.
    #[prop(nullable)]
    pub problem: Option<Problem>,
}

impl Row {
    /// The row of an event. `copy_of` tells where the copy of an attachment is, if the host keeps one.
    pub fn from_protocol(
        protocol::Row { number, content }: protocol::Row,
        copy_of: &impl Fn(&protocol::Attachment) -> Option<String>,
    ) -> Self {
        let row = |kind, text| Self {
            number: number as f64,
            kind,
            text,
            message: None,
            mark: None,
            tool: None,
            status: None,
            output: None,
            exit: None,
            requests: Vec::new(),
            attachments: Vec::new(),
        };
        match content {
            Content::Message {
                id,
                text,
                attachments,
                mark,
            } => Self {
                message: Some(id.0),
                mark: mark.map(Mark::from),
                attachments: attachments
                    .iter()
                    .map(|attachment| Attachment::new(attachment, copy_of(attachment)))
                    .collect(),
                ..row(RowKind::Message, text)
            },
            Content::Answer(text) => row(RowKind::Answer, text),
            Content::Tool {
                tool,
                summary,
                status,
                output,
                requests,
            } => Self {
                tool: Some(tool),
                status: Some(status.into()),
                output: output.map(|event| event as f64),
                requests: requests.into_iter().map(RequestLine::from).collect(),
                ..row(RowKind::Tool, summary)
            },
            Content::Request(line) => Self {
                requests: vec![line.into()],
                ..row(RowKind::Request, String::new())
            },
            Content::Problem(text) => row(RowKind::Problem, text),
            Content::Stopped => row(RowKind::Stopped, String::new()),
            Content::Ended { status, errors } => Self {
                exit: Some(status),
                ..row(RowKind::Ended, errors)
            },
            Content::Interrupted => row(RowKind::Interrupted, String::new()),
        }
    }
}

impl From<protocol::Mark> for Mark {
    fn from(mark: protocol::Mark) -> Self {
        match mark {
            protocol::Mark::Waiting => Self::Waiting,
            protocol::Mark::Blocked => Self::Blocked,
        }
    }
}

impl From<protocol::ToolStatus> for ToolStatus {
    fn from(status: protocol::ToolStatus) -> Self {
        match status {
            protocol::ToolStatus::Running => Self::Running,
            protocol::ToolStatus::Waiting => Self::Waiting,
            protocol::ToolStatus::Done => Self::Done,
            protocol::ToolStatus::Failed => Self::Failed,
            protocol::ToolStatus::Refused => Self::Refused,
            protocol::ToolStatus::Stopped => Self::Stopped,
        }
    }
}

impl News {
    /// What new events change. `copy_of` is as in [`Row::from_protocol`].
    pub fn from_protocol(
        news: protocol::News,
        copy_of: &impl Fn(&protocol::Attachment) -> Option<String>,
    ) -> Self {
        let tools = news.tools.into_iter();
        let tools = tools.map(|(row, status, output)| ToolNews {
            row: row as f64,
            status: status.into(),
            output: output.map(|event| event as f64),
        });
        let requests = news.requests.into_iter();
        let requests = requests.map(|(row, line)| RequestNews {
            row: row as f64,
            line: line.into(),
        });
        let blocked = news.blocked.into_iter();
        let blocked = blocked.map(|(first, through)| Blocked {
            first: first as f64,
            through: through as f64,
        });
        Self {
            text: news.text,
            taken: news.taken.map(|number| number as f64),
            blocked: blocked.collect(),
            tools: tools.collect(),
            requests: requests.collect(),
            rows: news
                .rows
                .into_iter()
                .map(|row| Row::from_protocol(row, copy_of))
                .collect(),
            problem: None,
        }
    }
}

impl From<Problem> for News {
    fn from(problem: Problem) -> Self {
        Self {
            text: String::new(),
            taken: None,
            blocked: Vec::new(),
            tools: Vec::new(),
            requests: Vec::new(),
            rows: Vec::new(),
            problem: Some(problem),
        }
    }
}
