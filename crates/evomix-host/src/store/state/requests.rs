use std::collections::HashMap;

use evomix_protocol::{About, Answer, Event, Grant, Request, SessionEvent, Why};

use super::Standing;

/// What a running agent has asked, and still waits for. The oldest comes first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct OpenRequests(Vec<OpenRequest>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenRequest {
    id: String,
    /// Of its event in the session.
    number: u64,
    /// When it was asked, in milliseconds since 1970.
    since: u64,
    /// What the agent asked.
    request: Request,
}

impl OpenRequests {
    /// What ends the open request with the same identifier as this one, because its agent does not wait
    /// for it any more.
    pub fn replaced_by(&self, event: &Event) -> Option<Event> {
        let Event::Asked { id, .. } = event else {
            return None;
        };
        let is_open = self.0.iter().any(|request| request.id == *id);
        is_open.then(|| Event::Withdrawn {
            id: id.clone(),
            why: Why::Over,
        })
    }

    pub fn ask(&mut self, id: &str, number: u64, request: &Request, now: u64) {
        self.0.push(OpenRequest {
            id: id.to_owned(),
            number,
            since: now,
            request: request.clone(),
        });
    }

    /// Returns false if there is none with this identifier.
    pub fn close(&mut self, id: &str) -> bool {
        let place = self.0.iter().position(|request| request.id == id);
        place.map(|place| self.0.remove(place)).is_some()
    }

    /// Closes the request, and tells whether its refusal ends the turn of the session. A refusal in a
    /// subagent ends only the subagent's turn.
    pub fn close_by(&mut self, id: &str, answer: &Answer) -> bool {
        let refuses_turn = matches!(answer, Answer::Refuse { goes_on: false, .. });
        let ends_turn = refuses_turn && self.is_top_level(id);
        self.close(id) && ends_turn
    }

    fn is_top_level(&self, id: &str) -> bool {
        self.0
            .iter()
            .any(|request| request.id == id && request.request.subagent.is_none())
    }

    /// The identifier and the request of the open one with this number.
    pub fn find(&self, number: u64) -> Option<(String, Request)> {
        let open = self.0.iter().find(|request| request.number == number)?;
        Some((open.id.clone(), open.request.clone()))
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn numbers(&self) -> Vec<u64> {
        self.0.iter().map(|request| request.number).collect()
    }

    pub fn waits_since(&self) -> Option<u64> {
        self.0.first().map(|request| request.since)
    }
}

/// Whether a person has allowed all changes to files for the session. Claude Code remembers that longer
/// than it runs.
pub(crate) fn has_allowed_edits(events: impl IntoIterator<Item = SessionEvent>) -> bool {
    let mut asked = HashMap::new();
    events
        .into_iter()
        .any(|SessionEvent { event, .. }| match event {
            Event::Asked { id, request } => {
                asked.insert(id, request);
                false
            }
            Event::Answered {
                id,
                answer: Answer::Allow { grants },
            } => {
                let about = asked.remove(&id).map(|request| request.about);
                let Some(About::Approval(approval)) = about else {
                    return false;
                };
                let mut allowed = grants
                    .iter()
                    .filter_map(|place| approval.grants.get(*place));
                allowed.any(|grant| matches!(grant, Grant::FileChanges { .. }))
            }
            _ => false,
        })
}

impl Standing {
    /// The open request with this number, and its identifier.
    pub fn open_request(&self, number: u64) -> Option<(String, Request)> {
        self.run.requests.find(number)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use evomix_protocol::SessionState::{Failed, Finished, NeedsAnswer, Stopped, Working};
    use evomix_protocol::{About, Action, Answer, Approval, Refusals, Request};

    use super::*;
    use crate::store::state::Standing;
    use crate::store::state::tests::{after, failed, message, taken, text};

    pub fn terminal() -> Request {
        Request {
            subagent: None,
            call: None,
            reason: None,
            refusals: Refusals::default(),
            about: About::Terminal,
        }
    }

    pub fn asked(id: &str) -> Event {
        Event::Asked {
            id: id.to_owned(),
            request: Box::new(terminal()),
        }
    }

    fn asked_by(subagent: &str, id: &str) -> Event {
        let request = Request {
            subagent: Some(subagent.to_owned()),
            ..terminal()
        };
        Event::Asked {
            id: id.to_owned(),
            request: Box::new(request),
        }
    }

    fn answered(id: &str, answer: Answer) -> Event {
        let id = id.to_owned();
        Event::Answered { id, answer }
    }

    pub fn allowed(id: &str) -> Event {
        let grants = Vec::new();
        answered(id, Answer::Allow { grants })
    }

    fn refused(id: &str, goes_on: bool) -> Event {
        let reason = None;
        answered(id, Answer::Refuse { reason, goes_on })
    }

    pub fn withdrawn(id: &str) -> Event {
        Event::Withdrawn {
            id: id.to_owned(),
            why: Why::Elsewhere,
        }
    }

    #[test]
    fn a_yes_to_all_changes_of_files_is_remembered() {
        let changes = Grant::FileChanges {
            folders: Vec::new(),
            commands: Vec::new(),
        };
        let approval = Approval {
            action: Action::Read("a".to_owned()),
            details: Vec::new(),
            grants: vec![Grant::SameTool, changes],
            only_subagent: false,
        };
        let wants = |id: &str| Event::Asked {
            id: id.to_owned(),
            request: Box::new(Request {
                about: About::Approval(approval.clone()),
                ..terminal()
            }),
        };
        let allows = |id: &str, places: &[usize]| {
            let grants = places.to_vec();
            answered(id, Answer::Allow { grants })
        };
        for (events, expected) in [
            (vec![wants("a"), allows("a", &[1])], true),
            (
                vec![wants("a"), asked("b"), allows("a", &[0, 1]), Event::Stopped],
                true,
            ),
            // EvoMix was closed, and then a start has failed.
            (
                vec![wants("a"), allows("a", &[1]), Event::Interrupted, failed()],
                true,
            ),
            (vec![wants("a"), allows("a", &[0])], false),
            (vec![wants("a"), allows("a", &[])], false),
            (vec![wants("a"), refused("a", true)], false),
            (vec![wants("a"), withdrawn("a")], false),
            // The next agent can use the same identifier for another request.
            (
                vec![wants("a"), Event::Stopped, asked("a"), allows("a", &[1])],
                false,
            ),
        ] {
            let numbered = (1..).zip(events.clone());
            let numbered = numbered.map(|(number, event)| SessionEvent { number, event });
            assert_eq!(has_allowed_edits(numbered), expected, "{events:?}");
        }
    }

    #[test]
    fn a_session_needs_an_answer_while_a_request_is_open() {
        for (events, state, open) in [
            (vec![asked("a")], NeedsAnswer, vec![1]),
            (
                vec![asked("a"), asked("b"), allowed("a")],
                NeedsAnswer,
                vec![2],
            ),
            (
                vec![asked("a"), asked("b"), allowed("a"), withdrawn("b")],
                Working,
                vec![],
            ),
            (vec![asked("a"), text()], NeedsAnswer, vec![1]),
            (vec![asked("a"), Event::Waiting], NeedsAnswer, vec![1]),
            (
                vec![asked("a"), Event::Waiting, allowed("a")],
                Finished,
                vec![],
            ),
            (
                vec![Event::Waiting, asked("a"), allowed("a")],
                Finished,
                vec![],
            ),
            (
                vec![Event::Waiting, asked("a"), failed(), allowed("a")],
                Failed,
                vec![],
            ),
            (vec![allowed("x"), withdrawn("y")], Working, vec![]),
        ] {
            let standing = after(&events);
            assert_eq!(standing.state(), state, "{events:?}");
            assert_eq!(standing.requests(), open, "{events:?}");
        }
    }

    #[test]
    fn no_request_outlives_its_agent() {
        let ended = Event::Ended {
            status: "exit status: 3".to_owned(),
            errors: String::new(),
        };
        for (end, at_work) in [
            (Event::Stopped, Stopped),
            (ended, Failed),
            (Event::Interrupted, Failed),
        ] {
            for (events, state) in [
                (vec![asked("a"), asked("b"), end.clone()], at_work),
                (vec![Event::Waiting, asked("a"), end], Finished),
            ] {
                let standing = after(&events);
                assert_eq!(standing.state(), state, "{events:?}");
                assert!(standing.requests().is_empty(), "{events:?}");
                assert_eq!(standing.waits_since(), None, "{events:?}");
            }
        }
    }

    #[test]
    fn the_next_agent_can_use_the_same_identifiers() {
        let next = [Event::Stopped, message("go on"), asked("a")];
        let standing = after(&[vec![asked("a")], next.to_vec()].concat());

        assert_eq!(standing.requests(), [4]);
    }

    #[test]
    fn a_refusal_that_ends_the_turn_stops_the_session() {
        let ends_turn = || vec![asked("a"), refused("a", false)];
        for (events, expected) in [
            ([ends_turn(), vec![Event::Waiting]].concat(), Stopped),
            (
                [ends_turn(), vec![text(), Event::Waiting]].concat(),
                Stopped,
            ),
            (
                [ends_turn(), vec![failed(), Event::Waiting]].concat(),
                Stopped,
            ),
            (
                [ends_turn(), vec![message("go on"), Event::Waiting]].concat(),
                Finished,
            ),
            (
                [ends_turn(), vec![taken(1), text(), Event::Waiting]].concat(),
                Finished,
            ),
            (
                [vec![asked("b")], ends_turn(), vec![Event::Waiting]].concat(),
                NeedsAnswer,
            ),
            (
                [
                    vec![asked("b")],
                    ends_turn(),
                    vec![withdrawn("b"), Event::Waiting],
                ]
                .concat(),
                Stopped,
            ),
            (
                vec![asked("a"), refused("a", true), Event::Waiting],
                Finished,
            ),
            (vec![refused("a", false), Event::Waiting], Finished),
        ] {
            assert_eq!(after(&events).state(), expected, "{events:?}");
        }
    }

    #[test]
    fn a_refusal_in_a_subagent_does_not_stop_the_session() {
        let events = [asked_by("helper", "a"), refused("a", false), Event::Waiting];

        assert_eq!(after(&events).state(), Finished);
    }

    #[test]
    fn an_open_request_is_found_by_its_number_until_it_is_answered() {
        let standing = after(&[text(), asked("a"), asked("b"), allowed("a")]);

        assert_eq!(standing.open_request(2), None);
        assert_eq!(standing.open_request(3), Some(("b".to_owned(), terminal())));
    }

    #[test]
    fn a_session_waits_since_its_oldest_open_request() {
        let mut standing = Standing::new(Working);
        for (event, now, since) in [
            (text(), 1, None),
            (asked("a"), 5, Some(5)),
            (asked("b"), 9, Some(5)),
            (allowed("a"), 12, Some(9)),
            (allowed("b"), 13, None),
        ] {
            standing.add(now, &event, now);
            assert_eq!(standing.waits_since(), since, "after {event:?}");
        }
    }
}
