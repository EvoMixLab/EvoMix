//! Passes on answers to requests, and holds new messages back while a refusal ends the turn.

use evomix_protocol::Answer;

use super::{Delivery, Reaction};
use crate::Agent;
use crate::message::Message;

impl<A: Agent> Delivery<A> {
    /// Passes on the answer. A refusal's reason is a message of the person, so it waits its turn like
    /// the others, and goes to the agent before the answer when it can.
    pub fn answer(
        &mut self,
        id: &str,
        answer: &Answer,
        reason: Option<(u64, Message)>,
        ends_turn: bool,
    ) -> Reaction {
        let mut reaction = Reaction::default();
        if let Some(reason) = reason {
            // The reason is a message like any other, so it waits its turn and keeps its order.
            self.waiting.push_back(reason);
            self.error_is_last = false;
            self.give(&mut reaction);
        }
        self.refused |= ends_turn;
        let step = self.agent.answer(id, answer);
        self.take_in(step, &mut reaction);
        reaction
    }

    /// Whether the agent has been given a text that it can still take.
    pub fn has_open_text(&self) -> bool {
        !self.is_over && !self.given.is_empty()
    }
}
