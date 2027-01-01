//! Passes on answers to requests, and holds new messages back while a refusal ends the turn.

use evomix_protocol::Answer;

use super::{Delivery, Reaction};
use crate::Agent;
use crate::message::Message;

impl<A: Agent> Delivery<A> {
    /// Passes on the answer, after a refusal's reason has gone to the agent as a message first.
    pub fn answer(
        &mut self,
        id: &str,
        answer: &Answer,
        reason: Option<(u64, Message)>,
        ends_turn: bool,
    ) -> Reaction {
        let mut reaction = Reaction::default();
        if let Some(reason) = reason {
            // The reason explains the answer, so it goes ahead of the messages that wait.
            self.waiting.push_front(reason);
            self.hand_over(1, vec![Vec::new()], &mut reaction);
        }
        self.refused |= ends_turn;
        let step = self.agent.answer(id, answer);
        self.take_in(step, &mut reaction);
        reaction
    }

    /// Whether the agent has been given a text that it has not taken yet.
    pub fn has_open_text(&self) -> bool {
        !self.given.is_empty()
    }
}
