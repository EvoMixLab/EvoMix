use evomix_protocol::{Event, SessionState};

const TITLE_LENGTH: usize = 80;

/// What the database keeps about a session besides its events. Only the events change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Standing {
    /// The first line of the first message that has text.
    pub title: String,
    pub state: SessionState,
    /// The number in the last `Taken`.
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
    /// Whether the agent has taken a message since then.
    has_taken: bool,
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

    /// Remembers the conversation of the agent that the session goes on with.
    fn keep_conversation(&mut self, event: &Event) {
        match event {
            Event::Ready { session } => {
                self.run.ready = Some(session.clone());
                self.run.has_taken = false;
            }
            Event::Taken { through } => {
                self.taken = *through;
                self.run.has_taken = true;
                if self.resume.is_some() {
                    self.resume.clone_from(&self.run.ready);
                }
            }
            Event::Text(_) | Event::ToolStarted { .. } if self.run.has_taken => {
                self.resume.clone_from(&self.run.ready);
            }
            _ => {}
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
            Event::Failed(_) if at_work => self.run.has_failed = true,
            Event::Failed(_) => self.state = SessionState::Failed,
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

    fn after(events: &[Event]) -> Standing {
        let mut standing = Standing::new(Working);
        for event in events {
            standing.add(event, 7);
        }
        standing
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
        let fails = [Failed, Failed, Finished, Stopped, Failed];
        for (event, expected) in [
            (message("a"), goes_on),
            (text(), goes_on),
            (started(), goes_on),
            (failed(), [Working, NeedsAnswer, Failed, Failed, Failed]),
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
        ] {
            assert_eq!(after(&events).state, expected, "{events:?}");
        }
    }

    #[test]
    fn a_session_goes_on_with_the_conversation_that_has_an_answer() {
        let answered = [ready("a"), taken(1), text()];
        for (events, resume) in [
            (vec![ready("a"), taken(1)], None),
            (vec![ready("a"), text()], None),
            (answered.to_vec(), Some("a")),
            (vec![ready("a"), taken(1), started()], Some("a")),
            ([&answered[..], &[ready("b")]].concat(), Some("a")),
            ([&answered[..], &[ready("b"), text()]].concat(), Some("a")),
            ([&answered[..], &[ready("b"), taken(5)]].concat(), Some("b")),
        ] {
            assert_eq!(after(&events).resume.as_deref(), resume, "{events:?}");
        }
        assert_eq!(after(&[ready("a"), taken(1), taken(5)]).taken, 5);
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
