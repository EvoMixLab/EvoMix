//! From the request of an agent to what the panel shows.

use evomix_protocol::{
    self as protocol, About, Action, Approval, EditKind, FileEdit, Grant, Place, Request,
};

use super::{
    Answer, AnswerKind, Detail, FileChange, FileKind, NotCompared, Offer, OfferKind, OpenRequest,
    PlaceKind, ReadRequest, Refusals, Right, RightKind,
};
use crate::exact::{Exact, Role};
use crate::problem::{Problem, ProblemCode};
use crate::request_line::RequestTopic;

impl From<Result<OpenRequest, Problem>> for ReadRequest {
    fn from(read: Result<OpenRequest, Problem>) -> Self {
        match read {
            Ok(request) => Self {
                request: Some(request),
                problem: None,
            },
            Err(problem) => Self {
                request: None,
                problem: Some(problem),
            },
        }
    }
}

impl OpenRequest {
    /// Fails if the panel cannot show it. Without `whole`, a long text has a gap.
    pub fn read(request: Request, whole: bool) -> Result<Self, Problem> {
        let About::Approval(Approval {
            action,
            details,
            grants,
            only_subagent,
        }) = request.about
        else {
            return Err(unknown());
        };
        let reason = request.reason.as_deref();
        let details = details.iter().map(|detail| Detail {
            name: name(&detail.name),
            value: Exact::new(&detail.value, Role::Allowed, whole),
        });
        Ok(Self {
            subagent: request.subagent.as_deref().map(name),
            reason: reason.map(|reason| Exact::new(reason, Role::Words, whole)),
            refusals: request.refusals.into(),
            details: details.collect(),
            offers: grants.iter().map(Offer::read).collect::<Result<_, _>>()?,
            only_subagent,
            ..Self::about(action, whole)?
        })
    }

    /// What the agent wants to do, and nothing else.
    fn about(action: Action, whole: bool) -> Result<Self, Problem> {
        match action {
            Action::Command {
                command,
                folder,
                shell,
                rights,
            } => Ok(Self {
                text: Some(Exact::new(&command, Role::Allowed, whole)),
                folder: Some(name(&folder)),
                shell: shell.as_deref().map(name),
                rights: rights.iter().map(Right::from).collect(),
                ..Self::empty(RequestTopic::Command)
            }),
            Action::Files(edits) => {
                let files = edits.into_iter().map(|edit| FileChange::new(edit, whole));
                let files: Vec<FileChange> = files.collect();
                let topic = match &files[..] {
                    [file] => file.kind.into(),
                    _ => RequestTopic::Change,
                };
                Ok(Self {
                    files,
                    ..Self::empty(topic)
                })
            }
            _ => Err(unknown()),
        }
    }

    fn empty(topic: RequestTopic) -> Self {
        Self {
            topic,
            subagent: None,
            reason: None,
            refusals: protocol::Refusals::default().into(),
            text: None,
            folder: None,
            shell: None,
            rights: Vec::new(),
            files: Vec::new(),
            details: Vec::new(),
            offers: Vec::new(),
            only_subagent: false,
        }
    }
}

/// No adapter reports such a request before the panel can show it.
fn unknown() -> Problem {
    let reason = "This version of EvoMix cannot show what the agent asks.".to_owned();
    Problem::new(ProblemCode::Database, None, Some(reason))
}

fn name(text: &str) -> Exact {
    Exact::new(text, Role::Name, false)
}

impl FileChange {
    fn new(edit: FileEdit, whole: bool) -> Self {
        let (kind, to, to_leads_to) = match &edit.kind {
            EditKind::Create => (FileKind::Create, None, None),
            EditKind::Change => (FileKind::Change, None, None),
            EditKind::Delete => (FileKind::Delete, None, None),
            EditKind::Move { to, leads_to } => (
                FileKind::Move,
                Some(name(to)),
                leads_to.as_deref().map(name),
            ),
        };
        let [added, removed] = changed_lines(&edit.difference);
        Self {
            path: name(&edit.path),
            kind,
            to,
            to_leads_to,
            leads_to: edit.leads_to.as_deref().map(name),
            is_outside: edit.is_outside,
            difference: Exact::new(&edit.difference, Role::File, whole),
            added: added as f64,
            removed: removed as f64,
            not_compared: edit.not_compared.map(NotCompared::from),
        }
    }
}

/// How many lines are new, and how many are gone. The names of the two files can stand in front.
fn changed_lines(difference: &str) -> [usize; 2] {
    let begins = |line: &str| line.starts_with("@@");
    let has_parts = difference.lines().any(begins);
    let lines = difference.lines();
    let lines = lines.skip_while(|line| has_parts && !begins(line));
    let mut counts = [0; 2];
    for line in lines {
        match line.as_bytes().first() {
            Some(b'+') => counts[0] += 1,
            Some(b'-') => counts[1] += 1,
            _ => {}
        }
    }
    counts
}

impl From<FileKind> for RequestTopic {
    fn from(kind: FileKind) -> Self {
        match kind {
            FileKind::Create => Self::Create,
            FileKind::Change => Self::Change,
            FileKind::Delete => Self::Delete,
            FileKind::Move => Self::Move,
        }
    }
}

impl From<protocol::NotCompared> for NotCompared {
    fn from(reason: protocol::NotCompared) -> Self {
        match reason {
            protocol::NotCompared::TooBig => Self::TooBig,
            protocol::NotCompared::NotText => Self::NotText,
            protocol::NotCompared::NotFound => Self::NotFound,
            protocol::NotCompared::NotReadable => Self::NotReadable,
            protocol::NotCompared::Unclear => Self::Unclear,
        }
    }
}

impl From<protocol::Refusals> for Refusals {
    fn from(refusals: protocol::Refusals) -> Self {
        Self {
            ends_turn: refusals.ends_turn,
            goes_on: refusals.goes_on,
            with_reason: refusals.with_reason,
        }
    }
}

impl From<&protocol::Right> for Right {
    fn from(right: &protocol::Right) -> Self {
        let (kind, place) = match right {
            protocol::Right::Read(place) => (RightKind::Read, Some(place)),
            protocol::Right::Write(place) => (RightKind::Write, Some(place)),
            protocol::Right::Closed(place) => (RightKind::Closed, Some(place)),
            protocol::Right::Network => (RightKind::Network, None),
        };
        let (place, text) = place.map(named).unzip();
        Self {
            kind,
            place,
            name: text.flatten().map(name),
        }
    }
}

fn named(place: &Place) -> (PlaceKind, Option<&str>) {
    match place {
        Place::Path(path) => (PlaceKind::Path, Some(path)),
        Place::Pattern(pattern) => (PlaceKind::Pattern, Some(pattern)),
        Place::WholeDisk => (PlaceKind::WholeDisk, None),
        Place::SystemFiles => (PlaceKind::SystemFiles, None),
        Place::Project { folder } => (PlaceKind::Project, folder.as_deref()),
        Place::Temporary => (PlaceKind::Temporary, None),
        Place::Other(other) => (PlaceKind::Other, Some(other)),
    }
}

impl Offer {
    fn read(grant: &Grant) -> Result<Self, Problem> {
        let (kind, folder) = match grant {
            Grant::SameCommand { folder } => (OfferKind::SameCommand, folder.as_deref()),
            Grant::SameFiles => (OfferKind::SameFiles, None),
            _ => return Err(unknown()),
        };
        let texts = folder.map(name).into_iter().collect();
        Ok(Self { kind, texts })
    }
}

impl From<Answer> for protocol::Answer {
    fn from(answer: Answer) -> Self {
        match answer.kind {
            AnswerKind::Allow => Self::Allow {
                grants: answer.grants.iter().map(|place| *place as usize).collect(),
            },
            AnswerKind::Refuse => Self::Refuse {
                reason: answer.reason,
                goes_on: answer.goes_on,
            },
        }
    }
}
