use evomix_protocol::{Event, SessionEvent, SessionState};

const TITLE_LENGTH: usize = 80;

/// What the database keeps about a session besides its events. Only the events change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Standing {
    /// The first line of the first message that has text.
    pub title: String,
    pub state: SessionState,
    /// The agent does not get the messages up to this number again. It has them in the conversation
    /// that it goes on with, or a hook has blocked them. As long as there is no such conversation,
    /// later messages can be blocked too, and [`for_a_fresh_start`] finds them.
    pub taken: u64,
    /// The agent's own identifier of the session. None until an agent has answered, because there may
    /// be nothing to go on with.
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
    /// The number in the last `Taken` or `Blocked` since the agent has taken the first message of this
    /// run.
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
            // The conversation of this run may not exist yet.
            Event::Blocked { through, .. } if self.run.taken.is_none() => self.taken = *through,
            Event::Taken { through } | Event::Blocked { through, .. } => {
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

/// The messages for an agent that starts without an earlier conversation, which are all that no hook
/// has blocked. `events` are those after [`Standing::taken`]. They are few, because no agent has
/// answered yet.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "nothing starts an agent again before task 7 of #13"
    )
)]
pub(crate) fn for_a_fresh_start(
    events: impl IntoIterator<Item = SessionEvent>,
) -> Vec<(u64, String)> {
    let mut messages = Vec::new();
    // An agent deals with its texts in order, so a blocked one begins after the one before it.
    let mut last = 0;
    for SessionEvent { number, event } in events {
        match event {
            Event::Message { text, .. } => messages.push((number, text)),
            Event::Taken { through } => last = through,
            Event::Blocked { through, .. } => {
                messages.retain(|(number, _)| *number <= last || *number > through);
                last = through;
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

    fn blocked(through: u64) -> Event {
        let reason = "it has a password".to_owned();
        Event::Blocked { through, reason }
    }

    fn after(events: &[Event]) -> Standing {
        let mut standing = Standing::new(Working);
        for event in events {
            standing.add(event, 7);
        }
        standing
    }

    /// The last message that the agent does not get again, and the conversation that it goes on with.
    /// The first one is called "a".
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
            (blocked(1), has_error),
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
            (vec![text(), blocked(3), Event::Waiting], Failed),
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
    fn a_blocked_message_counts_like_a_taken_one_where_there_is_an_answer() {
        for (events, taken, resume) in [
            // It does not need an answer when nothing came before it.
            (vec![blocked(1)], 1, None),
            (vec![blocked(1), taken(3), text()], 3, Some("a")),
            (vec![taken(1), blocked(3)], 0, None),
            (vec![taken(1), blocked(3), text()], 3, Some("a")),
            (vec![taken(1), text(), blocked(3)], 3, Some("a")),
            // There may be nothing to go on with under the new name.
            (vec![taken(1), text(), ready("b"), blocked(3)], 3, Some("a")),
        ] {
            let (through, name) = next_start(&events);
            assert_eq!((through, name.as_deref()), (taken, resume), "{events:?}");
        }
    }

    #[test]
    fn a_fresh_start_leaves_out_what_a_hook_has_blocked() {
        let (ready, said) = (ready("a"), message("go on"));
        for (events, expected) in [
            (vec![&said, &ready, &taken(1), &Event::Waiting], vec![1]),
            (vec![&said, &ready, &blocked(1), &said], vec![4]),
            // The hook has let the first message through once.
            (
                vec![&said, &ready, &taken(1), &ready, &blocked(1), &said],
                vec![6],
            ),
            (
                vec![&said, &ready, &taken(1), &said, &blocked(4), &said],
                vec![1, 6],
            ),
            // One text can have several messages.
            (
                vec![&said, &ready, &taken(1), &said, &said, &blocked(5)],
                vec![1],
            ),
            // The next agent got the first message again, and then the hook has looked at the third.
            (
                vec![
                    &said,
                    &ready,
                    &taken(1),
                    &said,
                    &blocked(4),
                    &ready,
                    &taken(1),
                    &said,
                    &said,
                    &blocked(8),
                ],
                vec![1, 9],
            ),
        ] {
            let mut standing = Standing::new(Working);
            events.iter().for_each(|event| standing.add(event, 0));
            let entries = (1..).zip(&events).map(|(number, event)| SessionEvent {
                number,
                event: Event::clone(event),
            });

            let entries = entries.filter(|entry| entry.number > standing.taken);
            let given = for_a_fresh_start(entries);

            let numbers: Vec<_> = given.iter().map(|(number, _)| *number).collect();
            assert_eq!(numbers, expected, "{events:?}");
            assert_eq!(standing.resume, None);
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
