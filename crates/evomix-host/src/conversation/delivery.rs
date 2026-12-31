#[cfg(test)]
mod claude_code;
#[cfg(test)]
mod made_up;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::mem::take;
use std::ops::RangeInclusive;

use crate::attachments::Files;
use crate::message::Message;
use crate::session::Unread;
use crate::{Agent, AgentKind, Attachment, Event, Part, Setup, Step};

/// Which messages the agent of one run has got, and which wait. It does no input or output.
pub struct Delivery<A> {
    agent: A,
    files: Files,
    /// Messages that the agent has not got yet, the oldest first.
    waiting: VecDeque<(u64, Message)>,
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
    /// Whether the agent can only go on after a new start.
    is_over: bool,
}

/// What follows for the program, the database and the run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reaction {
    pub lines: Vec<String>,
    pub events: Vec<Event>,
    /// The attachments of each message for the next text. Somebody has to look at their files, and
    /// to pass on to [`Delivery::found`] what the agent gets.
    pub wanted: Vec<Vec<Attachment>>,
    /// The agent has to go. The next message starts it again.
    pub stop: bool,
}

impl<A: Agent> Delivery<A> {
    pub fn new(agent: A, unread: Unread) -> Self {
        Self {
            agent,
            files: unread.files,
            waiting: unread.messages.into(),
            given: Vec::new(),
            is_ready: false,
            is_working: false,
            has_answered: false,
            has_failed: false,
            error_is_last: false,
            is_over: false,
        }
    }

    pub fn start(&mut self, setup: &Setup) -> Reaction {
        let step = self.agent.start(setup);
        self.react(step)
    }

    /// Takes a message that has just been stored under this number.
    pub fn message(&mut self, number: u64, message: Message) -> Reaction {
        self.waiting.push_back((number, message));
        self.error_is_last = false;
        let mut reaction = Reaction::default();
        self.give(&mut reaction);
        reaction
    }

    /// Takes what the agent gets for the attachments that the last reaction has named.
    pub fn found(&mut self, _files: Vec<Vec<Part>>) -> Reaction {
        Reaction::default()
    }

    /// Reads a line that the agent wrote.
    pub fn receive(&mut self, line: &str) -> Reaction {
        let step = self.agent.receive(line);
        self.react(step)
    }

    fn react(&mut self, step: Step) -> Reaction {
        let mut reaction = Reaction::default();
        self.take_in(step, &mut reaction);
        reaction
    }

    fn take_in(&mut self, step: Step, reaction: &mut Reaction) {
        reaction.lines.extend(step.lines);
        self.is_over |= step.start_again;
        for event in step.events {
            let event = self.checked(event);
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
        while self.takes_messages()
            && let Some((messages, text)) = self.next_text()
        {
            self.given.push(messages.clone());
            self.is_working = true;
            let step = self.agent.send(messages, &[Part::Text(text)]);
            self.take_in(step, reaction);
        }
    }

    /// An agent whose turn fails is about to wait, or to go.
    fn takes_messages(&self) -> bool {
        let while_working = A::TAKES_MESSAGES_WHILE_WORKING && !self.has_failed;
        self.is_ready && !self.is_over && (while_working || !self.is_working)
    }

    /// The messages that wait, with an empty line between them, as far as they fit into one text. Of
    /// equal messages in a row, it has one. Returns their numbers with it.
    fn next_text(&mut self) -> Option<(RangeInclusive<u64>, String)> {
        let (first, message) = self.waiting.pop_front()?;
        let mut text = message.text;
        let mut last = first;
        let mut length = text.chars().count();
        let mut beginning_of_last = 0;
        while let Some((number, message)) = self.waiting.front() {
            let message = &message.text;
            if text[beginning_of_last..] != *message {
                length += 2 + message.chars().count();
                if length > A::LONGEST_TEXT {
                    break;
                }
                text.push_str("\n\n");
                beginning_of_last = text.len();
                text.push_str(message);
            }
            last = *number;
            self.waiting.pop_front();
        }
        Some((first..=last, text))
    }
}

fn misses(agent: AgentKind) -> Event {
    let name = agent.name();
    Event::Failed(format!(
        "{name} has not got every message.\n\
         Send a message to start {name} again. It then gets everything that it has missed."
    ))
}
