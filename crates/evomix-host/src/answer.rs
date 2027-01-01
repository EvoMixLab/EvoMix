use std::collections::HashSet;

use evomix_protocol::ends_answer;

use crate::{Event, Step};

/// The answer that the conversation shows last. It can consist of several messages of the agent.
#[derive(Default)]
pub struct Answer {
    /// The messages that arrived in pieces and are not finished yet.
    streamed: HashSet<String>,
    /// The message that the answer ends with. None when the next text begins an answer of its own.
    last: Option<String>,
}

impl Answer {
    pub fn piece(&mut self, message: String, text: String) -> Event {
        self.streamed.insert(message.clone());
        self.text(message, text)
    }

    /// Codex also repeats a message that arrived in pieces, which is left out.
    pub fn whole(&mut self, message: String, text: String) -> Option<Event> {
        if self.streamed.remove(&message) || text.is_empty() {
            return None;
        }
        Some(self.text(message, text))
    }

    /// The events after which the conversation begins an answer of its own. Everything else can stand
    /// between two texts of one.
    pub fn end_at(&mut self, step: &Step) {
        if step.events.iter().any(ends_answer) {
            self.last = None;
        }
    }

    /// Without an empty line, a message would run into the one right before it.
    fn text(&mut self, message: String, mut text: String) -> Event {
        let last = self.last.replace(message.clone());
        if last.is_some_and(|last| last != message) {
            text.insert_str(0, "\n\n");
        }
        Event::Text(text)
    }
}
