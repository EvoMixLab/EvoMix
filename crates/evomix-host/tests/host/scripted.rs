use evomix_host::{Agent, Event, Setup, Step, Version};

/// The agent in `programs/scripted-agent`.
pub struct Scripted;

impl Agent for Scripted {
    const PROGRAM: &'static str = "scripted-agent";
    const LOWEST_VERSION: Version = Version::new(1, 10, 0);

    fn arguments(&self, setup: &Setup) -> Vec<String> {
        setup.resume.iter().cloned().collect()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        line("hello")
    }

    fn send(&mut self, message: &str) -> Step {
        line(message)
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

/// The scripted agent, told the variables of its session in its argument.
pub struct Told;

impl Agent for Told {
    const PROGRAM: &'static str = Scripted::PROGRAM;
    const LOWEST_VERSION: Version = Scripted::LOWEST_VERSION;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        Vec::new()
    }

    fn arguments_to_pass_on(&self, variables: &[(&str, &str)]) -> Vec<String> {
        let variables = variables
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        vec![variables.collect::<Vec<_>>().join(" ")]
    }

    fn start(&mut self, setup: &Setup) -> Step {
        Scripted.start(setup)
    }

    fn send(&mut self, message: &str) -> Step {
        Scripted.send(message)
    }

    fn receive(&mut self, output: &str) -> Step {
        Scripted.receive(output)
    }
}

fn line(text: &str) -> Step {
    Step {
        lines: vec![text.to_owned()],
        ..Step::default()
    }
}
