use evomix_protocol::{Event, SessionEvent, SessionState};

const TITLE_LENGTH: usize = 80;

/// What the database keeps about a session besides its events. Only the events change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Standing {
    /// The first line of the first message that has text.
    pub title: String,
    pub state: SessionState,
    /// The last message in the conversation that the agent goes on with. The agent does not get the
    /// messages up to it again.
    pub taken: u64,
    /// The agent's own identifier of that conversation. None until an agent has answered, because
    /// there may be nothing to go on with.
    pub resume: Option<String>,
    /// When the last message was stored, in milliseconds since 1970.
    pub last_message: u64,
    run: Run,
}

/// What only matters while the agent runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Run {
    /// The identifier in the last `Ready`.
    ready: Option<String>,
    /// The number in the last `Taken` of this run.
    taken: Option<u64>,
    /// Whether there was an error that the agent has not got over yet.
    has_failed: bool,
}

impl Standing {
    pub fn new(state: SessionState) -> Self {
        Self {
            title: String::new(),
            state,
            taken: 0,
            resume: None,
            last_message: 0,
            run: Run::default(),
        }
    }

    pub fn add(&mut self, event: &Event, now: u64) {
        if let Event::Message { text, .. } = event {
            if self.title.is_empty() {
                self.title = title(text);
            }
            self.last_message = now;
        }
        self.keep_conversation(event);
        self.change_state(event);
    }

    /// Remembers the conversation of the agent that the session goes on with, and what it contains.
    fn keep_conversation(&mut self, event: &Event) {
        match event {
            Event::Ready { session } => {
                self.run.ready = Some(session.clone());
                self.run.taken = None;
            }
            Event::Taken { through } => {
                self.run.taken = Some(*through);
                if self.resume.is_some() {
                    self.go_on();
                }
            }
            Event::Text(_) | Event::ToolStarted { .. } => self.go_on(),
            _ => {}
        }
    }

    /// The conversation of this run is the one that the session goes on with.
    fn go_on(&mut self) {
        if let Some(through) = self.run.taken {
            self.taken = through;
            self.resume.clone_from(&self.run.ready);
        }
    }

    fn change_state(&mut self, event: &Event) {
        let at_work = matches!(
            self.state,
            SessionState::Working | SessionState::NeedsAnswer
        );
        match event {
            Event::Message { .. } | Event::Text(_) | Event::ToolStarted { .. } => {
                self.state = SessionState::Working;
                self.run.has_failed = false;
            }
            Event::Failed(_) | Event::Blocked { .. } if at_work => self.run.has_failed = true,
            Event::Failed(_) | Event::Blocked { .. } => self.state = SessionState::Failed,
            Event::Waiting if at_work && !self.run.has_failed => {
                self.state = SessionState::Finished;
            }
            Event::Stopped if at_work => self.state = SessionState::Stopped,
            Event::Waiting | Event::Ended { .. } | Event::Interrupted if at_work => {
                self.state = SessionState::Failed;
            }
            // Named one by one, so that a new kind of event needs a decision here.
            Event::Waiting | Event::Stopped | Event::Ended { .. } | Event::Interrupted => {}
            Event::Ready { .. } | Event::Taken { .. } | Event::ToolFinished { .. } => {}
            Event::FileChanged { .. } | Event::Usage { .. } => {}
        }
    }
}

/// The messages for the next agent when it starts. `events` are those after [`Standing::taken`].
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "nothing starts an agent again before task 7 of #13"
    )
)]
pub(crate) fn for_the_next_agent(
    events: impl IntoIterator<Item = SessionEvent>,
) -> Vec<(u64, String)> {
    let mut messages = Vec::new();
    for SessionEvent { number, event } in events {
        match event {
            Event::Message { text, .. } => messages.push((number, text)),
            // The hook would block them again, and everything else that is in the same text.
            Event::Blocked { first, through, .. } => {
                messages.retain(|(number, _)| !(first..=through).contains(number));
            }
            _ => {}
        }
    }
    messages
}

fn title(text: &str) -> String {
    let mut lines = text.lines().map(str::trim);
    let line = lines.find(|line| !line.is_empty()).unwrap_or_default();
    line.chars().take(TITLE_LENGTH).collect()
}

#[cfg(test)]
mod tests {
    use evomix_protocol::MessageId;
    use evomix_protocol::SessionState::{Failed, Finished, NeedsAnswer, Stopped, Working};

    use super::*;

    fn message(text: &str) -> Event {
        Event::Message {
            id: MessageId("m".to_owned()),
            text: text.to_owned(),
        }
    }

    fn ready(session: &str) -> Event {
        Event::Ready {
            session: session.to_owned(),
        }
    }

    fn text() -> Event {
        Event::Text("piece".to_owned())
    }

    fn started() -> Event {
        Event::ToolStarted {
            id: "t".to_owned(),
            tool: "shell".to_owned(),
            input: "ls".to_owned(),
        }
    }

    fn failed() -> Event {
        Event::Failed("out of credit".to_owned())
    }

    fn taken(through: u64) -> Event {
        Event::Taken { through }
    }

    fn blocked(first: u64, through: u64) -> Event {
        Event::Blocked {
            first,
            through,
            reason: "it has a password".to_owned(),
        }
    }

    fn after(events: &[Event]) -> Standing {
        let mut standing = Standing::new(Working);
        for event in events {
            standing.add(event, 7);
        }
        standing
    }

    /// The last message in the conversation that the agent goes on with, and the name of it. The
    /// first one is called "a".
    fn next_start(events: &[Event]) -> (u64, Option<String>) {
        let standing = after(&[&[ready("a")], events].concat());
        (standing.taken, standing.resume)
    }

    #[test]
    fn every_event_in_every_state() {
        let finished = Event::ToolFinished {
            id: "t".to_owned(),
            output: String::new(),
            failed: true,
        };
        let ended = Event::Ended {
            status: "exit status: 3".to_owned(),
            errors: String::new(),
        };
        let changed = Event::FileChanged { path: "/a".into() };
        let usage = Event::Usage {
            input_tokens: 1,
            output_tokens: 1,
        };
        let states = [Working, NeedsAnswer, Finished, Stopped, Failed];
        let goes_on = [Working; 5];
        let has_error = [Working, NeedsAnswer, Failed, Failed, Failed];
        let fails = [Failed, Failed, Finished, Stopped, Failed];
        for (event, expected) in [
            (message("a"), goes_on),
            (text(), goes_on),
            (started(), goes_on),
            (failed(), has_error),
            (blocked(1, 1), has_error),
            (
                Event::Waiting,
                [Finished, Finished, Finished, Stopped, Failed],
            ),
            (
                Event::Stopped,
                [Stopped, Stopped, Finished, Stopped, Failed],
            ),
            (ended, fails),
            (Event::Interrupted, fails),
            (ready("a"), states),
            (taken(1), states),
            (finished, states),
            (changed, states),
            (usage, states),
        ] {
            for (before, after) in states.into_iter().zip(expected) {
                let mut standing = Standing::new(before);
                standing.add(&event, 0);
                assert_eq!(standing.state, after, "{event:?} while {before:?}");
            }
        }
    }

    #[test]
    fn an_error_counts_only_if_the_agent_does_not_get_over_it() {
        for (events, expected) in [
            (vec![failed(), text(), Event::Waiting], Finished),
            (vec![failed(), started(), Event::Waiting], Finished),
            (vec![failed(), Event::Waiting], Failed),
            (vec![failed(), message("go on"), Event::Waiting], Finished),
            (vec![text(), failed(), Event::Waiting], Failed),
            (vec![text(), blocked(3, 3), Event::Waiting], Failed),
        ] {
            assert_eq!(after(&events).state, expected, "{events:?}");
        }
    }

    #[test]
    fn a_session_goes_on_with_the_conversation_that_has_an_answer() {
        for (events, taken, resume) in [
            (vec![taken(1)], 0, None),
            (vec![text()], 0, None),
            (vec![taken(1), text()], 1, Some("a")),
            (vec![taken(1), started()], 1, Some("a")),
            (vec![taken(1), taken(5), text()], 5, Some("a")),
            (vec![taken(1), text(), taken(5)], 5, Some("a")),
            (vec![taken(1), text(), ready("b"), text()], 1, Some("a")),
            (vec![taken(1), text(), ready("b"), taken(5)], 5, Some("b")),
        ] {
            let (through, name) = next_start(&events);
            assert_eq!((through, name.as_deref()), (taken, resume), "{events:?}");
        }
    }

    #[test]
    fn a_blocked_message_is_in_no_conversation() {
        for (events, taken, resume) in [
            (vec![blocked(1, 1)], 0, None),
            (vec![blocked(1, 1), taken(3), text()], 3, Some("a")),
            (vec![taken(1), blocked(3, 3), text()], 1, Some("a")),
            (vec![taken(1), text(), blocked(3, 3)], 1, Some("a")),
            // There may be nothing to go on with under the new name.
            (
                vec![taken(1), text(), ready("b"), blocked(3, 3)],
                1,
                Some("a"),
            ),
        ] {
            let (through, name) = next_start(&events);
            assert_eq!((through, name.as_deref()), (taken, resume), "{events:?}");
        }
    }

    /// The messages for the agent that starts after these events, which have the numbers from 1 on.
    fn given_after(events: &[Event]) -> Vec<u64> {
        let standing = after(events);
        let entries = (1..).zip(events).map(|(number, event)| SessionEvent {
            number,
            event: event.clone(),
        });
        let entries = entries.filter(|entry| entry.number > standing.taken);
        let messages = for_the_next_agent(entries);
        messages.into_iter().map(|(number, _)| number).collect()
    }

    #[test]
    fn the_next_agent_gets_what_the_last_one_has_not_taken() {
        let said = || message("go on");
        for (events, expected) in [
            (vec![said()], vec![1]),
            // Nothing shows that there is a conversation to go on with.
            (vec![said(), ready("a"), taken(1), Event::Waiting], vec![1]),
            (vec![said(), ready("a"), taken(1), text()], vec![]),
            (vec![said(), ready("a"), taken(1), text(), said()], vec![5]),
        ] {
            assert_eq!(given_after(&events), expected, "{events:?}");
        }
    }

    #[test]
    fn the_next_agent_gets_nothing_that_a_hook_has_blocked() {
        let said = || message("go on");
        for (events, expected) in [
            (vec![said(), ready("a"), blocked(1, 1), said()], vec![4]),
            // One text can have several messages.
            (
                vec![said(), ready("a"), taken(1), said(), said(), blocked(4, 5)],
                vec![1],
            ),
            // The hook has let the messages through once.
            (
                vec![
                    said(),
                    said(),
                    ready("a"),
                    taken(2),
                    ready("b"),
                    blocked(1, 2),
                    said(),
                ],
                vec![7],
            ),
            // The hook has looked at the second message in a run whose conversation is lost.
            (
                vec![
                    said(),
                    said(),
                    ready("a"),
                    taken(1),
                    blocked(2, 2),
                    Event::Stopped,
                    said(),
                    ready("b"),
                    taken(1),
                    text(),
                ],
                vec![7],
            ),
        ] {
            assert_eq!(given_after(&events), expected, "{events:?}");
        }
    }

    #[test]
    fn the_first_line_of_the_first_message_is_the_title() {
        for (texts, title) in [
            (
                vec!["\n  Fix the login \nPlease"],
                "Fix the login".to_owned(),
            ),
            (
                vec![" \n", "Add a test", "And another"],
                "Add a test".to_owned(),
            ),
            (vec![&"é".repeat(100)[..]], "é".repeat(80)),
        ] {
            let events: Vec<_> = texts.iter().map(|text| message(text)).collect();
            let standing = after(&events);
            assert_eq!((standing.title, standing.last_message), (title, 7));
        }
        assert_eq!(after(&[ready("a"), text()]).last_message, 0);
    }
}
