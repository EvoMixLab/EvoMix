use evomix_host::{Agent, Event, Setup, Step, Version};

/// The agent in `programs/scripted-agent`.
pub struct Scripted;

impl Agent for Scripted {
    const PROGRAM: &'static str = "scripted-agent";
    const LOWEST_VERSION: Version = Version::new(1, 10, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = true;
    const LONGEST_TEXT: usize = usize::MAX;

    fn arguments(&self, setup: &Setup) -> Vec<String> {
        setup.resume.iter().cloned().collect()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        line("hello")
    }

    fn send(&mut self, _number: u64, message: &str) -> Step {
        let Some(rest) = message.strip_prefix("note this and ") else {
            return line(message);
        };
        Step {
            events: vec![Event::Text("noted".to_owned())],
            ..line(rest)
        }
    }

    fn receive(&mut self, output: &str) -> Step {
        let event = match output.split_once(' ') {
            Some(("ready", session)) => Event::Ready {
                session: session.to_owned(),
            },
            Some(("text", text)) => Event::Text(text.to_owned()),
            None if output == "waiting" => Event::Waiting,
            None if output == "question" => return line("the answer"),
            _ => Event::Text(format!("not expected: {output}")),
        };
        Step {
            events: vec![event],
            ..Step::default()
        }
    }
}

fn line(text: &str) -> Step {
    Step {
        lines: vec![text.to_owned()],
        ..Step::default()
    }
}
