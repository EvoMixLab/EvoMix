use std::collections::VecDeque;
use std::ops::RangeInclusive;

use evomix_host::{Agent, AgentKind, Choices, Counts, Event, Mode, Part, Setup, Step, Version};
use evomix_protocol::{About, Answer, Refusals, Request};

/// The agent in `programs/scripted-agent`, which gets messages also while it works.
pub type Scripted = Adapter<true>;

/// The same agent. `Adapter<false>` gets a text only when it has dealt with the one before.
#[derive(Default)]
pub struct Adapter<const WHILE_WORKING: bool> {
    is_ready: bool,
    /// The texts that the program has not dealt with yet, and how many messages are left of each.
    open: VecDeque<(u64, usize)>,
    /// Whether the program has said something about the first of them.
    has_begun: bool,
}

impl<const WHILE_WORKING: bool> Adapter<WHILE_WORKING> {
    /// The first thing that the program says about a text also shows that it has taken it.
    fn about_text(&mut self, event: Option<Event>) -> Step {
        let first = self.open.front().filter(|_| !self.has_begun);
        let taken = first.map(|(through, _)| Event::Taken { through: *through });
        self.has_begun = !self.open.is_empty();
        Step {
            events: taken.into_iter().chain(event).collect(),
            ..Step::default()
        }
    }

    /// The program reads the next message, if there is one.
    fn end_message(&mut self) -> Step {
        let mut step = self.about_text(None);
        if let Some((_, left)) = self.open.front_mut() {
            *left -= 1;
            if *left == 0 {
                self.open.pop_front();
                self.has_begun = false;
            }
        }
        step.events
            .extend(self.open.is_empty().then_some(Event::Waiting));
        step
    }
}

impl<const WHILE_WORKING: bool> Agent for Adapter<WHILE_WORKING> {
    /// Only its name counts here.
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "scripted-agent";
    const LOWEST_VERSION: Version = Version::new(1, 10, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = WHILE_WORKING;
    const LONGEST_TEXT: usize = usize::MAX;
    const TAKES_REASONS: bool = false;
    const MODES: &'static [Mode] = &[];
    const EFFORTS: Option<&'static [&'static str]> = None;

    fn arguments(&self, setup: &Setup) -> Vec<String> {
        setup.resume.iter().cloned().collect()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        line("hello")
    }

    fn answer(&mut self, _request: &str, _answer: &Answer) -> Step {
        Step {
            events: vec![Event::Failed(
                "the scripted agent takes no answers".to_owned(),
            )],
            ..Step::default()
        }
    }

    fn send(&mut self, numbers: RangeInclusive<u64>, input: &[Part]) -> Step {
        let [Part::Text(text)] = input else {
            return self.about_text(Some(Event::Text(format!("no text: {input:?}"))));
        };
        if !self.is_ready || !(WHILE_WORKING || self.open.is_empty()) {
            return self.about_text(Some(Event::Text(format!("too early: {text}"))));
        }
        let messages: Vec<_> = text.split("\n\n").collect();
        self.open.push_back((*numbers.end(), messages.len()));
        let mut step = Step::default();
        for message in messages {
            let rest = message.strip_prefix("note this and ");
            let noted = rest.map(|_| Event::Text("noted".to_owned()));
            step.events.extend(noted);
            step.lines.push(rest.unwrap_or(message).to_owned());
        }
        step
    }

    fn choose(&mut self, _choices: &Choices) -> Counts {
        Counts::Already
    }

    fn is_at_work(&self) -> bool {
        !self.open.is_empty()
    }

    fn receive(&mut self, output: &str) -> Step {
        match output.split_once(' ') {
            Some(("ready", session)) => {
                self.is_ready = true;
                let session = session.to_owned();
                self.about_text(Some(Event::Ready { session }))
            }
            Some(("text", text)) => self.about_text(Some(Event::Text(text.to_owned()))),
            Some(("failed", reason)) => self.about_text(Some(Event::Failed(reason.to_owned()))),
            Some(("asked", id)) => self.about_text(Some(asked(id))),
            None if output == "waiting" => self.end_message(),
            None if output == "question" => line("the answer"),
            None if output == "again" => Step {
                start_again: true,
                ..Step::default()
            },
            _ => self.about_text(Some(Event::Text(format!("not expected: {output}")))),
        }
    }
}

/// A request that only its identifier tells apart from others.
fn asked(id: &str) -> Event {
    let request = Request {
        subagent: None,
        call: None,
        reason: None,
        refusals: Refusals::default(),
        about: About::Terminal,
    };
    Event::Asked {
        id: id.to_owned(),
        request: Box::new(request),
    }
}

fn line(text: &str) -> Step {
    Step {
        lines: vec![text.to_owned()],
        ..Step::default()
    }
}
