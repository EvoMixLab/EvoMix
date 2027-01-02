//! A small agent, and short names for what it gets and says.

use std::path::Path;

use evomix_protocol::{About, Action, Approval, Refusals, Request};

use super::*;
use crate::{AttachmentKind, MessageId, Mode, Version};

/// An agent whose lines are the texts that it gets. It reads what its adapter should say, such as
/// `taken, x`. With `thinks`, it has begun something by itself and says nothing until `waiting`.
#[derive(Default)]
pub struct Small<const WHILE_WORKING: bool, const LONGEST: usize = 10> {
    /// The texts that it has not dealt with.
    open: VecDeque<RangeInclusive<u64>>,
    thinks: bool,
}

impl<const WHILE_WORKING: bool, const LONGEST: usize> Agent for Small<WHILE_WORKING, LONGEST> {
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "small";
    const LOWEST_VERSION: Version = Version::new(1, 0, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = WHILE_WORKING;
    const LONGEST_TEXT: usize = LONGEST;
    const TAKES_REASONS: bool = false;
    const MODES: &'static [Mode] = &[];
    const EFFORTS: Option<&'static [&'static str]> = None;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        Vec::new()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        step(["hello"], [])
    }

    fn send(&mut self, messages: RangeInclusive<u64>, input: &[Part]) -> Step {
        self.open.push_back(messages);
        let line = |part: &Part| match part {
            Part::Text(text) => text.clone(),
            Part::Picture(path) => format!("picture {path}"),
            Part::File(path) => format!("file {path}"),
        };
        Step {
            lines: input.iter().map(line).collect(),
            ..Step::default()
        }
    }

    /// The name of the model says from when on it counts.
    fn choose(&mut self, choices: &Choices) -> Counts {
        match choices.model.as_deref() {
            Some("next") => Counts::WithNextText,
            Some("later") => Counts::AfterNewStart,
            _ => Counts::Already,
        }
    }

    fn is_at_work(&self) -> bool {
        self.thinks || !self.open.is_empty()
    }

    fn answer(&mut self, request: &str, answer: &evomix_protocol::Answer) -> Step {
        // An agent that cannot take answers says so, as the real adapters do.
        if request.starts_with("unanswerable") {
            return crate::agent::answers_unsupported(Self::KIND);
        }
        Step {
            lines: vec![format!("answer {request} {answer:?}")],
            ..Step::default()
        }
    }

    fn receive(&mut self, line: &str) -> Step {
        let mut all = Step::default();
        for word in line.split(", ") {
            let mut next = || self.open.pop_front().unwrap_or(0..=0);
            all.events.push(match word {
                "taken" => taken(*next().end()),
                "blocked" => blocked(next()),
                "ready" => ready(),
                "failed" => failed(),
                "thinks" => {
                    self.thinks = true;
                    continue;
                }
                "waiting" => {
                    self.thinks = false;
                    Event::Waiting
                }
                "again" => {
                    all.start_again = true;
                    continue;
                }
                piece => {
                    if let Some(tool) = piece.strip_prefix("tool ") {
                        tool_started(tool)
                    } else if let Some(words) = piece.strip_prefix("ask with ") {
                        let (id, call) = words.split_once(' ').unwrap_or((words, ""));
                        asked_with(id, Some(call))
                    } else if let Some(id) = piece.strip_prefix("ask files ") {
                        asked_to_change_files(id)
                    } else {
                        match piece.strip_prefix("ask ") {
                            Some(id) => asked_event(id),
                            None => text(piece),
                        }
                    }
                }
            });
        }
        all
    }
}

pub fn step<const LINES: usize, const EVENTS: usize>(
    lines: [&str; LINES],
    events: [Event; EVENTS],
) -> Step {
    Step {
        lines: lines.map(ToOwned::to_owned).into(),
        events: events.into(),
        ..Step::default()
    }
}

pub fn reaction<const LINES: usize, const EVENTS: usize>(
    lines: [&str; LINES],
    events: [Event; EVENTS],
) -> Reaction {
    let Step { lines, events, .. } = step(lines, events);
    Reaction {
        lines,
        events,
        ..Reaction::default()
    }
}

pub fn missed() -> Event {
    Event::Failed(
        "Codex has not got every message.\n\
         Send a message to start Codex again. It then gets everything that it has missed."
            .to_owned(),
    )
}

pub fn ready() -> Event {
    let session = "s1".to_owned();
    Event::Ready { session }
}

pub fn message(text: &str) -> Message {
    message_with(text, &[])
}

/// A message with files that have these names. What ends in `.png` is a picture.
pub fn message_with(text: &str, names: &[&str]) -> Message {
    Message {
        id: MessageId(String::new()),
        text: text.to_owned(),
        attachments: names.iter().map(|name| attachment(name)).collect(),
    }
}

pub fn attachment(name: &str) -> Attachment {
    let kind = if name.ends_with(".png") {
        AttachmentKind::Picture
    } else {
        AttachmentKind::File
    };
    Attachment {
        id: name.to_owned(),
        kind,
        name: name.to_owned(),
        path: Some(format!("/{name}")),
        size: Some(1),
        modified: None,
        copy: None,
    }
}

pub fn failed() -> Event {
    Event::Failed("out of credit".to_owned())
}

pub fn text(piece: &str) -> Event {
    Event::Text(piece.to_owned())
}

/// A question that the agent asks, and that offers every way of refusing.
pub fn asked_event(id: &str) -> Event {
    asked_with(id, None)
}

/// A question that names the call of a tool, or none.
pub fn asked_with(id: &str, call: Option<&str>) -> Event {
    let refusals = Refusals {
        ends_turn: true,
        goes_on: true,
        with_reason: true,
    };
    let request = Request {
        subagent: None,
        call: call.map(str::to_owned),
        reason: None,
        refusals,
        about: About::Terminal,
    };
    Event::Asked {
        id: id.to_owned(),
        request: Box::new(request),
    }
}

/// A question that asks to change files, such as the adapter of Codex reports.
pub fn asked_to_change_files(id: &str) -> Event {
    asked_with_action(id, Action::Files(Vec::new()))
}

/// A question about a request to change files, with this action.
pub fn asked_with_action(id: &str, action: Action) -> Event {
    let refusals = Refusals {
        ends_turn: true,
        goes_on: true,
        with_reason: true,
    };
    let approval = Approval {
        action,
        details: Vec::new(),
        grants: Vec::new(),
        only_subagent: false,
    };
    let request = Request {
        subagent: None,
        call: None,
        reason: None,
        refusals,
        about: About::Approval(approval),
    };
    Event::Asked {
        id: id.to_owned(),
        request: Box::new(request),
    }
}

/// A tool call that the agent has started.
pub fn tool_started(id: &str) -> Event {
    Event::ToolStarted {
        id: id.to_owned(),
        tool: "shell".to_owned(),
        input: "ls".to_owned(),
    }
}

pub fn taken(through: u64) -> Event {
    Event::Taken { through }
}

pub fn blocked(messages: RangeInclusive<u64>) -> Event {
    Event::Blocked {
        first: *messages.start(),
        through: *messages.end(),
        reason: "it has a password".to_owned(),
    }
}

pub fn begun_with<const WHILE_WORKING: bool, const LONGEST: usize>(
    messages: Vec<(u64, Message)>,
) -> Delivery<Small<WHILE_WORKING, LONGEST>> {
    let files = Files::new(Path::new("/c").into(), [].into());
    Delivery::new(Small::default(), Unread { messages, files })
}

/// An agent that has not got these messages yet. They have the numbers from 1 on.
pub fn begun<const WHILE_WORKING: bool>(texts: &[&str]) -> Delivery<Small<WHILE_WORKING>> {
    let messages = texts.iter().map(|text| message(text));
    begun_with((1..).zip(messages).collect())
}

/// An agent that has got this message, which is number 1.
pub fn asked<const WHILE_WORKING: bool>(message: &str) -> Delivery<Small<WHILE_WORKING>> {
    let mut delivery = begun(&[message]);
    assert_eq!(
        delivery.receive("ready"),
        reaction([message], [ready()]),
        "{message}"
    );
    delivery
}
