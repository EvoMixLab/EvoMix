//! Which calls a request may name: only those that the agent has reported since it started.

use super::Delivery;
use crate::{Agent, Event};

impl<A: Agent> Delivery<A> {
    /// Notes a call that the agent has started. A request that names any other call keeps its line
    /// without the call, so that it still has a line of its own.
    pub(super) fn named(&mut self, mut event: Event) -> Event {
        if let Event::ToolStarted { id, .. } = &event {
            self.calls.insert(id.clone());
        }
        if let Event::Asked { request, .. } = &mut event
            && request
                .call
                .as_ref()
                .is_some_and(|call| !self.calls.contains(call))
        {
            request.call = None;
        }
        event
    }
}
