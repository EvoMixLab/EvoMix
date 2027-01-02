//! What a conversation says about requests, for TypeScript. Objects cannot be unions there, so a line
//! has every field.

#[cfg(test)]
mod tests;

use evomix_protocol::{self as protocol, Grant, Outcome, Topic, Why};
use nsh_core::prelude::*;

/// What a conversation says about a request.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct RequestLine {
    /// The number of its event.
    pub number: f64,
    /// What it is about.
    pub topic: RequestTopic,
    /// The first line of what it is about, such as the command.
    pub summary: String,
    /// How many files or questions. Of anything else, there is one.
    pub count: f64,
    /// The name of the subagent that asks.
    #[prop(nullable)]
    pub subagent: Option<String>,
    /// The MCP server that asks, or that has the tool.
    #[prop(nullable)]
    pub server: Option<String>,
    /// How it has ended. Null while it is open.
    #[prop(nullable)]
    pub outcome: Option<RequestOutcome>,
    /// What was allowed for the session. Without anything, it was allowed once.
    pub grants: Vec<GrantLine>,
    /// Whether the grants count for nobody but the subagent.
    pub only_subagent: bool,
    /// What the person has said to a refusal.
    #[prop(nullable)]
    pub reason: Option<String>,
    /// Each question with its answer.
    pub replies: Vec<Reply>,
}

/// What a request is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum RequestTopic {
    /// Running a command.
    Command,
    /// Typing into a program that runs.
    Input,
    /// Creating a file.
    Create,
    /// Changing a file, or anything with several files.
    Change,
    /// Deleting a file.
    Delete,
    /// Moving a file.
    Move,
    /// Reading files.
    Read,
    /// Reading a web page.
    Fetch,
    /// Connecting to a host.
    Connect,
    /// Using a tool, often of an MCP server.
    Tool,
    /// More rights than the agent has.
    Rights,
    /// A plan.
    Plan,
    /// Questions, also those of an MCP server.
    Questions,
    /// A web page that an MCP server wants to have opened.
    Page,
    /// Something that only the terminal of the agent shows.
    Terminal,
}

/// How a request has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum RequestOutcome {
    /// The person has allowed it.
    Allowed,
    /// The person has refused it.
    Refused,
    /// The person has answered the questions.
    Replied,
    /// The answer does not fit the request.
    Misfit,
    /// Somebody has answered it somewhere else.
    Elsewhere,
    /// The agent did not need the answer any more.
    Over,
    /// A limit of the agent has passed.
    Expired,
    /// Its agent has gone before anybody answered.
    NotAnswered,
}

/// Something that was allowed for the session.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GrantLine {
    /// What it covers.
    pub kind: GrantKind,
    /// The rules or the folders.
    pub texts: Vec<String>,
}

/// What a grant covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum GrantKind {
    /// Covers the same as the request, and may be wider, such as every page of a site.
    Same,
    /// What matches these rules.
    Rules,
    /// All changes to files in these folders.
    FileChanges,
    /// Reading in these folders.
    Folders,
    /// These folders count like the one of the session.
    MoreFolders,
}

/// A question with its answer.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Reply {
    /// The question.
    pub question: String,
    /// What the answer is.
    pub kind: ReplyKind,
    /// The answer, if it has words.
    pub words: String,
}

/// What an answer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum ReplyKind {
    /// The question was left empty.
    Nothing,
    /// A text, a number, or the labels of what was chosen.
    Words,
    /// Yes.
    Yes,
    /// No.
    No,
    /// A secret, which EvoMix does not keep.
    Hidden,
}

impl From<protocol::RequestLine> for RequestLine {
    fn from(line: protocol::RequestLine) -> Self {
        let mut shown = Self {
            number: line.number as f64,
            topic: line.topic.into(),
            summary: line.summary,
            count: line.count as f64,
            subagent: line.subagent,
            server: line.server,
            outcome: line.outcome.as_ref().map(RequestOutcome::from),
            grants: Vec::new(),
            only_subagent: false,
            reason: None,
            replies: Vec::new(),
        };
        match line.outcome {
            Some(Outcome::Allowed {
                grants,
                only_subagent,
            }) => {
                shown.grants = grants.into_iter().map(GrantLine::from).collect();
                shown.only_subagent = only_subagent;
            }
            Some(Outcome::Refused { reason }) => shown.reason = reason,
            Some(Outcome::Replied(replies)) => {
                shown.replies = replies.into_iter().map(Reply::from).collect();
            }
            Some(Outcome::Withdrawn(_) | Outcome::NotAnswered | Outcome::Misfit) | None => {}
        }
        shown
    }
}

impl From<&Outcome> for RequestOutcome {
    fn from(outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Allowed { .. } => Self::Allowed,
            Outcome::Refused { .. } => Self::Refused,
            Outcome::Replied(_) => Self::Replied,
            Outcome::Misfit => Self::Misfit,
            Outcome::Withdrawn(Why::Elsewhere) => Self::Elsewhere,
            Outcome::Withdrawn(Why::Over) => Self::Over,
            Outcome::Withdrawn(Why::Expired) => Self::Expired,
            Outcome::NotAnswered => Self::NotAnswered,
        }
    }
}

impl From<Grant> for GrantLine {
    fn from(grant: Grant) -> Self {
        let (kind, texts) = match grant {
            Grant::SameCommand { .. }
            | Grant::SameFiles
            | Grant::SameAddress
            | Grant::SameTool
            | Grant::SameRights => (GrantKind::Same, Vec::new()),
            Grant::Rules(rules) => (GrantKind::Rules, rules),
            Grant::FileChanges { folders, .. } => (GrantKind::FileChanges, folders),
            Grant::Folders(folders) => (GrantKind::Folders, folders),
            Grant::MoreFolders(folders) => (GrantKind::MoreFolders, folders),
        };
        Self { kind, texts }
    }
}

impl From<(String, protocol::Reply)> for Reply {
    fn from((question, reply): (String, protocol::Reply)) -> Self {
        let (kind, words) = match reply {
            protocol::Reply::Nothing => (ReplyKind::Nothing, String::new()),
            protocol::Reply::Words(words) => (ReplyKind::Words, words),
            protocol::Reply::YesNo(true) => (ReplyKind::Yes, String::new()),
            protocol::Reply::YesNo(false) => (ReplyKind::No, String::new()),
            protocol::Reply::Hidden => (ReplyKind::Hidden, String::new()),
        };
        Self {
            question,
            kind,
            words,
        }
    }
}

impl From<Topic> for RequestTopic {
    fn from(topic: Topic) -> Self {
        match topic {
            Topic::Command => Self::Command,
            Topic::Input => Self::Input,
            Topic::Create => Self::Create,
            Topic::Change => Self::Change,
            Topic::Delete => Self::Delete,
            Topic::Move => Self::Move,
            Topic::Read => Self::Read,
            Topic::Fetch => Self::Fetch,
            Topic::Connect => Self::Connect,
            Topic::Tool => Self::Tool,
            Topic::Rights => Self::Rights,
            Topic::Plan => Self::Plan,
            Topic::Questions => Self::Questions,
            Topic::Page => Self::Page,
            Topic::Terminal => Self::Terminal,
        }
    }
}
