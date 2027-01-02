//! From the request of an agent to what the panel shows.

use evomix_protocol::{self as protocol, About, Action, Approval, FileEdit, Grant, Place, Request};

use super::{
    Answer, AnswerKind, Detail, FileChange, Offer, OfferKind, OpenRequest, PlaceKind, ReadRequest,
    Refusals, Right, RightKind,
};
use crate::address::Address;
use crate::exact::{Exact, Role};
use crate::plan::readable;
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
        let about = match request.about {
            About::Approval(approval) => Self::approval(approval, whole),
            About::Terminal => Self::empty(RequestTopic::Terminal),
            About::Questions { .. } | About::Page { .. } => return Err(unknown()),
        };
        let words = |text: &str| Exact::new(text, Role::Words, whole);
        Ok(Self {
            subagent: request.subagent.map(|text| name(&text, whole)),
            reason: request.reason.as_deref().map(words),
            refusals: request.refusals.into(),
            ..about
        })
    }

    fn approval(approval: Approval, whole: bool) -> Self {
        Self {
            details: fields(&approval.details, whole),
            offers: offers(&approval.grants, whole),
            only_subagent: approval.only_subagent,
            ..Self::action(approval.action, whole)
        }
    }

    /// What the agent wants to do, and nothing else.
    fn action(action: Action, whole: bool) -> Self {
        let name = |text: &str| name(text, whole);
        match action {
            Action::Command {
                command,
                folder,
                shell,
                rights,
            } => Self {
                text: Some(Exact::new(&command, Role::Allowed, whole)),
                folder: Some(name(&folder)),
                shell: shell.as_deref().map(name),
                rights: self::rights(&rights, whole),
                ..Self::empty(RequestTopic::Command)
            },
            Action::Input { text, program } => Self {
                text: Some(Exact::new(&text, Role::Typed, whole)),
                target: Some(name(&program)),
                ..Self::empty(RequestTopic::Input)
            },
            Action::Files(edits) => Self::files(edits, whole),
            Action::Read(path) => Self {
                text: Some(name(&path)),
                ..Self::empty(RequestTopic::Read)
            },
            Action::Fetch { address } => Self {
                address: Some(Address::new(&address, whole)),
                ..Self::empty(RequestTopic::Fetch)
            },
            Action::Connect { host, protocol } => Self {
                address: Some(Address::of_host(&host, whole)),
                protocol: Some(name(&protocol)),
                ..Self::empty(RequestTopic::Connect)
            },
            Action::Tool {
                server,
                name: tool,
                about,
                input,
            } => Self {
                server: server.as_deref().map(name),
                tool: Some(name(&tool)),
                about: about.map(|text| Exact::new(&text, Role::Words, whole)),
                input: fields(&input, whole),
                ..Self::empty(RequestTopic::Tool)
            },
            Action::Rights(rights) => Self {
                rights: self::rights(&rights, whole),
                ..Self::empty(RequestTopic::Rights)
            },
            Action::Plan { text, file } => Self {
                // A long plan looks the same once all of it shows.
                markdown: readable(&text, &Exact::new(&text, Role::File, false)),
                text: Some(Exact::new(&text, Role::File, whole)),
                target: file.as_deref().map(name),
                ..Self::empty(RequestTopic::Plan)
            },
        }
    }

    fn files(edits: Vec<FileEdit>, whole: bool) -> Self {
        let files = edits.into_iter().map(|edit| FileChange::new(edit, whole));
        let files: Vec<FileChange> = files.collect();
        let topic = match &files[..] {
            [file] => file.kind.into(),
            _ => RequestTopic::Change,
        };
        Self {
            files,
            ..Self::empty(topic)
        }
    }

    fn empty(topic: RequestTopic) -> Self {
        Self {
            topic,
            subagent: None,
            reason: None,
            refusals: protocol::Refusals::default().into(),
            text: None,
            markdown: None,
            folder: None,
            shell: None,
            target: None,
            address: None,
            protocol: None,
            server: None,
            tool: None,
            about: None,
            input: Vec::new(),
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

pub(super) fn name(text: &str, whole: bool) -> Exact {
    Exact::new(text, Role::Name, whole)
}

fn names(texts: &[String], whole: bool) -> Vec<Exact> {
    texts.iter().map(|text| name(text, whole)).collect()
}

fn fields(details: &[protocol::Detail], whole: bool) -> Vec<Detail> {
    let fields = details.iter().map(|detail| Detail {
        name: name(&detail.name, whole),
        value: Exact::new(&detail.value, Role::Allowed, whole),
    });
    fields.collect()
}

fn rights(rights: &[protocol::Right], whole: bool) -> Vec<Right> {
    rights
        .iter()
        .map(|right| Right::new(right, whole))
        .collect()
}

fn offers(grants: &[Grant], whole: bool) -> Vec<Offer> {
    grants
        .iter()
        .map(|grant| Offer::new(grant, whole))
        .collect()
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

impl Right {
    fn new(right: &protocol::Right, whole: bool) -> Self {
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
            name: text.flatten().map(|text| name(text, whole)),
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
    fn new(grant: &Grant, whole: bool) -> Self {
        let names = |texts: &[String]| names(texts, whole);
        let (kind, texts) = match grant {
            Grant::SameCommand { folder } => (OfferKind::SameCommand, names(folder.as_slice())),
            Grant::SameFiles => (OfferKind::SameFiles, Vec::new()),
            Grant::SameAddress => (OfferKind::SameAddress, Vec::new()),
            Grant::SameTool => (OfferKind::SameTool, Vec::new()),
            Grant::SameRights => (OfferKind::SameRights, Vec::new()),
            Grant::Rules(rules) => (OfferKind::Rules, names(rules)),
            Grant::FileChanges { folders, .. } => (OfferKind::FileChanges, names(folders)),
            Grant::Folders(folders) => (OfferKind::Folders, names(folders)),
            Grant::MoreFolders(folders) => (OfferKind::MoreFolders, names(folders)),
        };
        let commands = match grant {
            Grant::FileChanges { commands, .. } => names(commands),
            _ => Vec::new(),
        };
        Self {
            kind,
            texts,
            commands,
        }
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
