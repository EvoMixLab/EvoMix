//! The bridge and the real ACP server of this crate, connected by two in-memory pipes.

use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::AcpServer;
use evomix_host::{Agent, ClaudeCode, Event, Part, Setup, Step};
use evomix_protocol::Answer;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};

use crate::TestResult;
use crate::stand_in::StandIn;

const FOLDER: &str = "/work";
/// The longest that the server may take to write each line.
const LIMIT: Duration = Duration::from_secs(10);

/// The bridge, and the server that it talks to through two pipes.
pub struct Link {
    bridge: ClaudeCode,
    to_server: DuplexStream,
    from_server: Lines<BufReader<DuplexStream>>,
    events: Vec<Event>,
    /// The number of the last message that the bridge was given.
    sent: u64,
    pub start_again: bool,
}

impl Link {
    pub async fn open(driver: Arc<StandIn>, resume: Option<&str>) -> TestResult<Self> {
        let (to_server, server_in) = tokio::io::duplex(1 << 16);
        let (server_out, from_server) = tokio::io::duplex(1 << 16);
        let server = AcpServer::with_driver(driver);
        tokio::spawn(server.serve(server_in, server_out));
        let mut link = Self {
            bridge: ClaudeCode::new(),
            to_server,
            from_server: BufReader::new(from_server).lines(),
            events: Vec::new(),
            sent: 0,
            start_again: false,
        };
        let setup = Setup {
            folder: FOLDER.into(),
            resume: resume.map(str::to_owned),
            model: None,
        };
        let step = link.bridge.start(&setup);
        link.apply(step).await?;
        Ok(link)
    }
    pub async fn send(&mut self, words: &str) -> TestResult {
        self.sent += 1;
        let step = self
            .bridge
            .send(self.sent..=self.sent, &[Part::Text(words.to_owned())]);
        self.apply(step).await
    }
    /// The person decides about a request.
    pub async fn answer(&mut self, request: &str, answer: &Answer) -> TestResult {
        let step = self.bridge.answer(request, answer);
        self.apply(step).await
    }
    /// Gives the server the lines of the bridge, and keeps what the bridge reports.
    async fn apply(&mut self, step: Step) -> TestResult {
        for line in step.lines {
            self.to_server
                .write_all(format!("{line}\n").as_bytes())
                .await?;
        }
        self.start_again |= step.start_again;
        self.events.extend(step.events);
        Ok(())
    }
    /// Gives the bridge each line of the server, until the events satisfy `done`.
    pub async fn read_until(&mut self, done: impl Fn(&[Event]) -> bool) -> TestResult {
        while !done(&self.events) {
            let line = tokio::time::timeout(LIMIT, self.from_server.next_line()).await??;
            let Some(line) = line else {
                return Err("the server closed its output".into());
            };
            let step = self.bridge.receive(&line);
            self.apply(step).await?;
        }
        Ok(())
    }
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
}

pub fn has_ready(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Ready { .. }))
}

pub fn has_asked(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Asked { .. }))
}

pub fn has_waiting(events: &[Event]) -> bool {
    events.iter().any(|event| matches!(event, Event::Waiting))
}
