//! Holds back a request to change files. The host cannot compare such a change with the disk yet.

use evomix_protocol::{About, Action, Answer, Approval};

use super::Delivery;
use crate::{Agent, AgentKind, Event, Step};

impl<A: Agent> Delivery<A> {
    /// The agent gets a refusal of a request to change files, and the journal gets a failure in its
    /// place. The disk checks replace this rule.
    pub(super) fn held_back(&mut self, event: Event) -> (Event, Option<Step>) {
        let Some(id) = asks_to_change_files(&event) else {
            return (event, None);
        };
        let refusal = Answer::Refuse {
            reason: None,
            goes_on: true,
        };
        let step = self.agent.answer(&id, &refusal);
        (held_back_failure(A::KIND), Some(step))
    }
}

/// The id of a request that asks to change files.
fn asks_to_change_files(event: &Event) -> Option<String> {
    let Event::Asked { id, request } = event else {
        return None;
    };
    let changes_files = matches!(
        request.about,
        About::Approval(Approval {
            action: Action::Files(_),
            ..
        })
    );
    changes_files.then(|| id.clone())
}

fn held_back_failure(agent: AgentKind) -> Event {
    let name = agent.name();
    Event::Failed(format!(
        "{name} wants to change files, and EvoMix cannot compare that with your disk yet.\n\
         EvoMix refused it."
    ))
}
