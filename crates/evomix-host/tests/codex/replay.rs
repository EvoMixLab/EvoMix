use std::collections::VecDeque;

use evomix_host::{Agent, Codex, Event, Part, Setup, Step};
use evomix_protocol::Answer;
use serde_json::Value;

use crate::TestResult;

/// A `Codex` with everything that it has written and reported.
pub struct Talk {
    codex: Codex,
    lines: VecDeque<String>,
    events: Vec<Event>,
    /// The number of the last message, as the host would count them.
    sent: u64,
    /// The last message that Codex has taken.
    pub taken: u64,
    pub start_again: bool,
}

impl Talk {
    pub fn start(mut codex: Codex, resume: Option<&str>, model: Option<&str>) -> Self {
        let setup = Setup {
            folder: "/work".into(),
            resume: resume.map(ToOwned::to_owned),
            model: model.map(ToOwned::to_owned),
        };
        let first = codex.start(&setup);
        let mut talk = Self {
            codex,
            lines: VecDeque::new(),
            events: Vec::new(),
            sent: 0,
            taken: 0,
            start_again: false,
        };
        talk.apply(first);
        talk
    }

    pub fn send(&mut self, message: &str) {
        self.send_together(&[message]);
    }

    /// Messages that have waited go to Codex as one text.
    pub fn send_together(&mut self, messages: &[&str]) {
        let first = self.sent + 1;
        self.sent += messages.len() as u64;
        let text = Part::Text(messages.join("\n\n"));
        let step = self.codex.send(first..=self.sent, &[text]);
        self.apply(step);
    }

    /// A message with attachments.
    pub fn send_parts(&mut self, input: &[Part]) {
        self.sent += 1;
        let step = self.codex.send(self.sent..=self.sent, input);
        self.apply(step);
    }

    /// What a person answers to the request with this identifier.
    pub fn answer(&mut self, request: &str, answer: &Answer) {
        let step = self.codex.answer(request, answer);
        self.apply(step);
    }

    pub fn receive(&mut self, line: &str) {
        let step = self.codex.receive(line);
        self.apply(step);
    }

    fn apply(&mut self, step: Step) {
        self.lines.extend(step.lines);
        self.start_again |= step.start_again;
        for event in step.events {
            match event {
                Event::Taken { through } => self.taken = through,
                event => self.events.push(event),
            }
        }
    }

    /// The lines that Codex has not read yet.
    pub fn take_lines(&mut self) -> TestResult<Vec<Value>> {
        let lines = self.lines.drain(..);
        Ok(lines
            .map(|line| serde_json::from_str(&line))
            .collect::<Result<_, _>>()?)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Plays a recorded session back. `! send` is a message of a person, `! answer` what they answer to
    /// a request, `<` a line of Codex, and `>` a line that has to be written to Codex at this point.
    pub fn replay(&mut self, recording: &str) -> TestResult<Vec<Event>> {
        let recording = recording.replace("{version}", env!("CARGO_PKG_VERSION"));
        for (number, line) in (1..).zip(recording.lines()) {
            if let Some(message) = line.strip_prefix("! send ") {
                self.send(message);
            } else if let Some(line) = line.strip_prefix("! answer ") {
                let (request, answer) = line.split_once(' ').ok_or("an answer to what?")?;
                self.answer(request, &serde_json::from_str(answer)?);
            } else if let Some(line) = line.strip_prefix("< ") {
                self.receive(line);
            } else if let Some(expected) = line.strip_prefix("> ") {
                let written = self.lines.pop_front().unwrap_or_else(|| "null".into());
                let expected: Value = serde_json::from_str(expected)?;
                let written: Value = serde_json::from_str(&written)?;
                assert_eq!(written, expected, "line {number} of the recording");
            }
        }
        assert_eq!(self.take_lines()?, Vec::<Value>::new(), "not recorded");
        Ok(self.take_events())
    }
}
