//! Gives a request to change files what the disk has said about it. A request that the disk
//! refused, or did not answer for, is refused here, and the journal gets a failure in its place.

use evomix_protocol::{About, Action, Answer, Approval, Request};

use super::Delivery;
use crate::agent::{LARGEST_REQUEST, NOT_SHOWN, stored_len};
use crate::disk::{Refusal, UNCHECKED};
use crate::{Agent, Event, Step};

impl<A: Agent> Delivery<A> {
    /// A request to change files gets the answer of the disk. One without an answer is refused, with
    /// the reason in the journal. The changes are part of the request, so a request that is too big
    /// to store with them is refused as well.
    pub(super) fn with_disk_answer(&mut self, event: Event) -> (Event, Option<Step>) {
        let Event::Asked { id, mut request } = event else {
            return (event, None);
        };
        let Some(what) = disk_request(&request) else {
            return (Event::Asked { id, request }, None);
        };
        let refusal = match self.checked.remove(&id) {
            Some(Ok(action)) => {
                if let About::Approval(approval) = &mut request.about {
                    approval.action = action;
                }
                if stored_len(&request) <= LARGEST_REQUEST {
                    return (Event::Asked { id, request }, None);
                }
                Refusal::TooBig
            }
            Some(Err(refusal)) => refusal,
            None => Refusal::Reason(UNCHECKED.to_owned()),
        };
        let name = A::KIND.name();
        self.refused(&id, &headline(name, what, &refusal))
    }

    /// The agent gets a refusal, and the journal gets a failure in its place that says why. An agent
    /// that cannot take the refusal waits for it, so the host stops it instead.
    fn refused(&mut self, id: &str, headline: &str) -> (Event, Option<Step>) {
        let refusal = Answer::Refuse {
            reason: A::TAKES_REASONS.then(|| NOT_SHOWN.to_owned()),
            goes_on: true,
        };
        let step = self.agent.answer(id, &refusal);
        let name = A::KIND.name();
        if passed_on(&step) {
            let failure = format!("{headline}\nEvoMix refused it.");
            return (Event::Failed(failure), Some(step));
        }
        // The agent waits for this answer, so its turn cannot end. The stop follows from this.
        self.is_over = true;
        self.is_working = false;
        let failure = format!(
            "{headline}\n\
             EvoMix could not refuse it, so it stopped {name}.\n\
             Send a message to start {name} again."
        );
        (Event::Failed(failure), Some(step))
    }
}

/// What a request asks for, in words, if it is a request to change files.
fn disk_request(request: &Request) -> Option<&'static str> {
    match &request.about {
        About::Approval(Approval {
            action: Action::Files(_),
            ..
        }) => Some("change files"),
        _ => None,
    }
}

/// The first line of a refusal: what the agent asked for, and why it is refused.
fn headline(name: &str, what: &str, refusal: &Refusal) -> String {
    match refusal {
        Refusal::TooBig => format!("{name} asked for something that is too big to show."),
        Refusal::Reason(reason) => format!("{name} wants to {what}, and {reason}."),
    }
}

/// An agent that takes no answers reports a failure, so a failure means the answer was not passed on.
fn passed_on(step: &Step) -> bool {
    !step
        .events
        .iter()
        .any(|event| matches!(event, Event::Failed(_)))
}
