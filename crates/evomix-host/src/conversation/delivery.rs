mod answers;
mod calls;
#[cfg(test)]
mod claude_code;
#[cfg(test)]
mod codex;
mod disk_answer;
#[cfg(test)]
mod made_up;
#[cfg(test)]
mod tests;

use std::collections::{HashSet, VecDeque};
use std::mem::{replace, take};
use std::ops::RangeInclusive;

use crate::attachments::Files;
use crate::disk::Checked;
use crate::message::{Load, Message};
use crate::session::Unread;
use crate::{
    Agent, AgentKind, Attachment, Choices, Counts, Event, Part, SendError, Setup, Step, Uses,
};

/// Which messages the agent of one run has got, and which wait. It does no input or output.
pub struct Delivery<A> {
    agent: A,
    files: Files,
    /// Messages that the agent has not got yet, the oldest first.
    waiting: VecDeque<(u64, Message)>,
    /// How many of them go into the next text, while somebody looks at their files.
    looking: Option<usize>,
    /// The texts that the agent has not dealt with yet, each by the numbers of its messages.
    given: Vec<RangeInclusive<u64>>,
    is_ready: bool,
    is_working: bool,
    /// Whether the agent has written something or used a tool since its start.
    has_answered: bool,
    /// Whether there was an error in this turn that the agent has not got over.
    has_failed: bool,
    /// Whether an error came after the last message, and nothing that the agent has written or done
    /// came after the error.
    error_is_last: bool,
    /// Whether a refusal ends the turn, so that new messages wait until the agent waits.
    refused: bool,
    /// Whether the agent can only go on after a new start.
    is_over: bool,
    /// From when on it works with what a person has chosen.
    choice: Counts,
    /// The calls of tools that the agent has reported since its start. A request may name only these.
    calls: HashSet<String>,
    /// What the disk has said about the requests of the step that is taken in. A request without an
    /// entry has not been looked at.
    checked: Checked,
}

/// What follows for the program, the database and the run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reaction {
    pub lines: Vec<String>,
    pub events: Vec<Event>,
    /// The attachments of each message for the next text. Somebody has to look at their files, and
    /// then to tell [`Delivery::found`] what the agent gets for each message.
    pub wanted: Vec<Vec<Attachment>>,
    /// What the agent works with, if that is news.
    pub uses: Option<Box<Uses>>,
    /// What a person has chosen counts from now on, and the agent has not told yet what it works with.
    pub choice_counts: bool,
    /// The agent has to go. The next message starts it again.
    pub stop: bool,
}

impl<A: Agent> Delivery<A> {
    pub fn new(agent: A, unread: Unread) -> Self {
        Self {
            agent,
            files: unread.files,
            waiting: unread.messages.into(),
            looking: None,
            given: Vec::new(),
            is_ready: false,
            is_working: false,
            has_answered: false,
            has_failed: false,
            error_is_last: false,
            refused: false,
            is_over: false,
            choice: Counts::Already,
            calls: HashSet::new(),
            checked: Checked::new(),
        }
    }

    pub fn start(&mut self, setup: &Setup) -> Reaction {
        self.calls.clear();
        let step = self.agent.start(setup);
        self.react(step)
    }

    /// Whether the agent has something to do, or will have it in a moment.
    pub fn is_at_work(&self) -> bool {
        !self.is_ready || self.works() || !self.waiting.is_empty()
    }

    /// Whether it works, also on something of its own that it has not said anything about.
    fn works(&self) -> bool {
        self.is_working || self.agent.is_at_work()
    }

    /// Takes what a person has chosen, while the agent waits. Returns whether it has to wait for the next
    /// message.
    pub fn choose(&mut self, choices: &Choices) -> bool {
        self.choice = self.agent.choose(choices);
        self.choice != Counts::Already
    }

    /// Whether this agent can take the next message, or only the one that starts after it. Fails if the
    /// message would join what the agent has begun by itself since a person has chosen something else.
    pub fn takes_next(&self) -> Result<bool, SendError> {
        match self.choice {
            Counts::Already => Ok(true),
            _ if self.works() => Err(SendError::AtWork),
            choice => Ok(choice == Counts::WithNextText),
        }
    }

    /// Takes a message that has just been stored under this number.
    pub fn message(&mut self, number: u64, message: Message) -> Reaction {
        self.waiting.push_back((number, message));
        self.error_is_last = false;
        let mut reaction = Reaction::default();
        self.give(&mut reaction);
        reaction
    }

    /// Takes the files for the attachments that were wanted.
    pub fn found(&mut self, files: Vec<Vec<Part>>) -> Reaction {
        let mut reaction = Reaction::default();
        // Otherwise somebody looks at them again when the agent takes messages.
        if let Some(count) = self.looking.take()
            && self.takes_messages()
        {
            self.hand_over(count, files, &mut reaction);
        }
        self.give(&mut reaction);
        reaction
    }

    /// Reads a line that the agent wrote, and gives the step that it makes. Before that step is taken
    /// in, the host looks at the disk for its requests.
    pub fn parse(&mut self, line: &str) -> Step {
        self.agent.receive(line)
    }

    /// Takes in a step, with what the disk has said about its requests.
    pub fn take(&mut self, step: Step, checked: Checked) -> Reaction {
        self.checked = checked;
        let reaction = self.react(step);
        self.checked.clear();
        reaction
    }

    /// Reads a line that the agent wrote, without a look at the disk. A request to change files is
    /// refused then.
    #[cfg(test)]
    pub fn receive(&mut self, line: &str) -> Reaction {
        let step = self.parse(line);
        self.take(step, Checked::new())
    }

    fn react(&mut self, step: Step) -> Reaction {
        let mut reaction = Reaction::default();
        self.take_in(step, &mut reaction);
        reaction
    }

    fn take_in(&mut self, step: Step, reaction: &mut Reaction) {
        reaction.lines.extend(step.lines);
        reaction.uses = step.uses.or(reaction.uses.take());
        self.is_over |= step.start_again;
        for event in step.events {
            let event = self.checked(event);
            let event = self.named(event);
            let (event, refusal) = self.with_disk_answer(event);
            match event {
                Event::Waiting => {
                    self.end_turn(reaction);
                    continue;
                }
                Event::Text(_) | Event::ToolStarted { .. } => {
                    self.is_working = true;
                    self.has_answered = true;
                    self.has_failed = false;
                    self.error_is_last = false;
                }
                Event::Failed(_) => {
                    self.has_failed = true;
                    self.error_is_last = true;
                }
                Event::Ready { .. } => self.is_ready = true,
                _ => {}
            }
            reaction.events.push(event);
            self.give(reaction);
            // The reply to a refusal comes after the failure that the host stores in its place.
            if let Some(refusal) = refusal {
                self.take_in(refusal, reaction);
            }
        }
        // It ends its turn first, if it has one.
        if self.is_over && !self.is_working {
            reaction.stop = true;
            if !self.waiting.is_empty() && !self.error_is_last {
                self.end_turn(reaction);
            }
        }
    }

    /// The database keeps `Taken` and `Blocked`, so a wrong one would hide messages from the agent for
    /// good. It is a mistake in the adapter, and becomes an error here.
    fn checked(&mut self, event: Event) -> Event {
        let (settled, through) = match &event {
            Event::Taken { through } => {
                let mut open = self.given.iter();
                (open.position(|text| text.end() == through), *through)
            }
            Event::Blocked { first, through, .. } => {
                let is_next = self.given.first() == Some(&(*first..=*through));
                (is_next.then_some(0), *through)
            }
            _ => return event,
        };
        if let Some(index) = settled {
            self.given.drain(..=index);
            return event;
        }
        self.is_over = true;
        let name = A::KIND.name();
        Event::Failed(format!(
            "EvoMix has lost track of what {name} knows.\n\
             Send a message to start {name} again. It then gets everything that it has missed.\n\
             {name} reported message {through} at the wrong time."
        ))
    }

    /// The agent waits. It goes on with the messages that wait, if there are any.
    fn end_turn(&mut self, reaction: &mut Reaction) {
        // Either it has dropped a message, or it has never worked. A new start can help with both.
        self.is_over |= self.has_failed && !(self.given.is_empty() && self.has_answered);
        // The reason for a refusal is a message that can come after a choice.
        self.is_over |= self.choice == Counts::AfterNewStart && !self.waiting.is_empty();
        let misses_messages = !(self.given.is_empty() && self.waiting.is_empty());
        let last = take(&mut self.given).pop();
        if let Some(last) = last
            && !self.is_over
        {
            let through = *last.end();
            reaction.events.push(Event::Taken { through });
        }
        self.is_working = false;
        self.has_failed = false;
        self.refused = false;
        if self.is_over && misses_messages && !self.error_is_last {
            // Otherwise the session would be finished, and nobody would look after the messages.
            reaction.events.push(misses(A::KIND));
            self.error_is_last = true;
        }
        if self.is_over || self.waiting.is_empty() {
            reaction.events.push(Event::Waiting);
        } else {
            self.give(reaction);
        }
    }

    /// Gives the agent the messages that wait, as soon as it takes them.
    fn give(&mut self, reaction: &mut Reaction) {
        while self.looking.is_none()
            && self.takes_messages()
            && let Some((count, attachments)) = self.next_text()
        {
            if attachments.iter().all(Vec::is_empty) {
                let no_files = vec![Vec::new(); attachments.len()];
                self.hand_over(count, no_files, reaction);
            } else {
                self.looking = Some(count);
                reaction.wanted = attachments;
            }
        }
    }

    /// Gives the agent this many of the messages that wait. Each different one has a list of files.
    fn hand_over(&mut self, count: usize, files: Vec<Vec<Part>>, reaction: &mut Reaction) {
        let (numbers, mut messages): (Vec<_>, Vec<_>) = self.waiting.drain(..count).unzip();
        let (Some(first), Some(last)) = (numbers.first(), numbers.last()) else {
            return;
        };
        messages.dedup_by(|next, last| next.says_the_same(last));
        self.given.push(*first..=*last);
        self.is_working = true;
        if replace(&mut self.choice, Counts::Already) != Counts::Already {
            reaction.choice_counts = true;
            reaction.uses = None;
        }
        let step = self.agent.send(*first..=*last, &input(messages, files));
        self.take_in(step, reaction);
    }

    /// An agent whose turn fails is about to wait, or to go. What a person has chosen for a text does
    /// not count in a turn that runs already, even if the agent has not said anything in it.
    fn takes_messages(&self) -> bool {
        let joins = A::TAKES_MESSAGES_WHILE_WORKING && !self.has_failed;
        let is_free = match self.choice {
            Counts::Already => joins || !self.is_working,
            Counts::WithNextText => !self.works(),
            Counts::AfterNewStart => false,
        };
        self.is_ready && !self.refused && !self.is_over && is_free
    }

    /// How many of the messages that wait fit into one text, and the attachments of each different
    /// one. Of equal messages in a row, the agent gets one.
    fn next_text(&self) -> Option<(usize, Vec<Vec<Attachment>>)> {
        let mut waiting = self.waiting.iter().map(|(_, message)| message);
        let mut last = waiting.next()?;
        let mut load = Load::of(last, &self.files);
        let mut attachments = vec![last.attachments.clone()];
        let mut count = 1;
        for message in waiting {
            if !message.says_the_same(last) {
                load = load.with(Load::of(message, &self.files));
                if load.check(A::LONGEST_TEXT).is_err() {
                    break;
                }
                attachments.push(message.attachments.clone());
                last = message;
            }
            count += 1;
        }
        Some((count, attachments))
    }
}

/// What an agent gets for these messages. Each begins with its files, and there is an empty line
/// between texts that follow each other.
fn input(messages: Vec<Message>, files: Vec<Vec<Part>>) -> Vec<Part> {
    let mut input = Vec::new();
    for (message, files) in messages.into_iter().zip(files) {
        let has_files = !files.is_empty();
        input.extend(files);
        if let Some(Part::Text(text)) = input.last_mut() {
            text.push_str("\n\n");
            text.push_str(&message.text);
        } else if !(has_files && message.text.is_empty()) {
            input.push(Part::Text(message.text));
        }
    }
    input
}

fn misses(agent: AgentKind) -> Event {
    let name = agent.name();
    Event::Failed(format!(
        "{name} has not got every message.\n\
         Send a message to start {name} again. It then gets everything that it has missed."
    ))
}
