#[cfg(test)]
mod tests;

use std::iter;

use super::summary::first_line;
use crate::{
    About, Action, Answer, EditKind, FileEdit, Grant, Input, Place, Question, Request, Right,
    Value, Why,
};

/// What a conversation says about a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestLine {
    /// The number of its event.
    pub number: u64,
    pub topic: Topic,
    /// The first line of what it is about, such as the command.
    pub summary: String,
    /// How many files or questions. Of anything else, there is one.
    pub count: usize,
    pub subagent: Option<String>,
    /// The MCP server that asks, or that has the tool.
    pub server: Option<String>,
    /// None while the request is open.
    pub outcome: Option<Outcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Command,
    Input,
    Create,
    /// Of one file, or anything with several.
    Change,
    Delete,
    Move,
    Read,
    Fetch,
    Connect,
    Tool,
    Rights,
    Plan,
    Questions,
    Page,
    Terminal,
}

/// How a request has ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Without a grant, it counted once. With `only_subagent`, the grants count for nobody else.
    Allowed {
        grants: Vec<Grant>,
        only_subagent: bool,
    },
    Refused {
        reason: Option<String>,
    },
    /// Each question with its answer.
    Replied(Vec<(String, Reply)>),
    /// The answer does not fit the request, so none of it is shown.
    Misfit,
    Withdrawn(Why),
    /// Its agent has gone before anybody answered.
    NotAnswered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Nothing,
    /// A text, a number, or the labels of what was chosen and the person's own text.
    Words(String),
    YesNo(bool),
    /// EvoMix does not keep a secret.
    Hidden,
}

/// What is needed of a request to say how it has ended.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    grants: Vec<Grant>,
    only_subagent: bool,
    questions: Vec<Question>,
}

/// The line of a request that has just been asked.
pub fn line(number: u64, request: Request) -> (RequestLine, Asked) {
    let mut asked = Asked::default();
    let (topic, text, count, server) = match request.about {
        About::Approval(approval) => {
            asked.grants = approval.grants;
            asked.only_subagent = approval.only_subagent;
            about_action(approval.action)
        }
        About::Questions {
            server,
            message,
            questions,
        } => {
            asked.questions = questions;
            let first = asked.questions.first();
            let text = first.map(|question| question.text.clone()).or(message);
            let count = asked.questions.len();
            (Topic::Questions, text.unwrap_or_default(), count, server)
        }
        About::Page {
            server, address, ..
        } => (Topic::Page, address, 1, Some(server)),
        About::Terminal => (Topic::Terminal, String::new(), 1, None),
    };
    let line = RequestLine {
        number,
        topic,
        summary: first_line(&text),
        count,
        subagent: request.subagent,
        server,
        outcome: None,
    };
    (line, asked)
}

/// The topic, the text, the number of files, and the server that has the tool.
fn about_action(action: Action) -> (Topic, String, usize, Option<String>) {
    let (topic, text) = match action {
        Action::Command { command, .. } => (Topic::Command, command),
        Action::Input { text, .. } => (Topic::Input, text),
        Action::Files(edits) => {
            let paths: Vec<_> = edits.iter().map(|edit| edit.path.as_str()).collect();
            return (of_files(&edits), paths.join(", "), edits.len(), None);
        }
        Action::Read(path) => (Topic::Read, path),
        Action::Fetch { address } => (Topic::Fetch, address),
        Action::Connect { host, .. } => (Topic::Connect, host),
        Action::Tool { server, name, .. } => return (Topic::Tool, name, 1, server),
        Action::Rights(rights) => {
            let places: Vec<_> = rights.iter().filter_map(place).collect();
            (Topic::Rights, places.join(", "))
        }
        Action::Plan { text, .. } => (Topic::Plan, text),
    };
    (topic, text, 1, None)
}

fn of_files(edits: &[FileEdit]) -> Topic {
    match edits {
        [edit] => match edit.kind {
            EditKind::Create => Topic::Create,
            EditKind::Change | EditKind::Replace => Topic::Change,
            EditKind::Delete => Topic::Delete,
            EditKind::Move { .. } => Topic::Move,
        },
        _ => Topic::Change,
    }
}

/// The place that a right is about, if it has a name of its own.
fn place(right: &Right) -> Option<&str> {
    let (Right::Read(place) | Right::Write(place) | Right::Closed(place)) = right else {
        return None;
    };
    match place {
        Place::Path(name) | Place::Pattern(name) | Place::Other(name) => Some(name),
        Place::Project { folder } => folder.as_deref(),
        Place::WholeDisk | Place::SystemFiles | Place::Temporary => None,
    }
}

pub fn outcome(asked: Asked, answer: Answer) -> Outcome {
    match answer {
        Answer::Allow { grants } => {
            let chosen: Option<Vec<Grant>> = grants
                .into_iter()
                .map(|place| asked.grants.get(place).cloned())
                .collect();
            match chosen {
                Some(grants) => Outcome::Allowed {
                    grants,
                    only_subagent: asked.only_subagent,
                },
                None => Outcome::Misfit,
            }
        }
        Answer::Refuse { reason, .. } => Outcome::Refused {
            reason: reason.filter(|text| !text.is_empty()),
        },
        Answer::Reply(values) => replies(asked.questions, values),
    }
}

/// Each question with its answer. Fewer values than questions leave the rest unanswered, and more values do not fit.
fn replies(questions: Vec<Question>, values: Vec<Option<Value>>) -> Outcome {
    if values.len() > questions.len() {
        return Outcome::Misfit;
    }
    let values = values.into_iter().chain(iter::repeat(None));
    let replies: Option<Vec<(String, Reply)>> = questions
        .into_iter()
        .zip(values)
        .map(|(question, value)| {
            let reply = match value {
                Some(value) => reply(&question.input, value)?,
                None => Reply::Nothing,
            };
            Some((question.text, reply))
        })
        .collect();
    replies.map_or(Outcome::Misfit, Outcome::Replied)
}

/// None when a chosen option is not among the options, or a secret question is not answered hidden.
fn reply(input: &Input, value: Value) -> Option<Reply> {
    // The host never stores a secret, only Hidden in its place, so no other answer can show it.
    if let Input::Text { secret: true, .. } = input {
        return matches!(value, Value::Hidden).then_some(Reply::Hidden);
    }
    let words = match value {
        Value::Choice { places, own } => {
            let options = match input {
                Input::Choice { options, .. } => options.as_slice(),
                _ => &[],
            };
            let labels: Vec<&str> = places
                .iter()
                .map(|place| options.get(*place).map(|option| option.label.as_str()))
                .collect::<Option<_>>()?;
            let own = own.as_deref().filter(|text| !text.is_empty());
            let words: Vec<&str> = labels.into_iter().chain(own).collect();
            words.join(", ")
        }
        Value::Text(text) => text,
        Value::Number(number) => number.to_string(),
        Value::YesNo(yes) => return Some(Reply::YesNo(yes)),
        Value::Hidden => return Some(Reply::Hidden),
    };
    if words.is_empty() {
        Some(Reply::Nothing)
    } else {
        Some(Reply::Words(words))
    }
}
