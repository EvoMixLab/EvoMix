use std::io;
use std::pin::pin;
use std::process::ExitStatus;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Split};
use tokio::net::unix::pipe;
use tokio::sync::{mpsc, watch};
use tokio::task::coop::consume_budget;
use tokio::time::timeout;

use crate::output::last_errors;
use crate::process::{Process, Streams};
use crate::{Agent, Event, Setup, Step};

/// For what is left in the pipe when the agent is gone. A program that the watcher could not find
/// may keep the pipe open.
const REST_LIMIT: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub enum Request {
    Send(String),
    Stop,
}

type Requests = mpsc::UnboundedReceiver<Request>;
type Output = Split<BufReader<pipe::Receiver>>;

/// Connects the program of an agent with its session.
pub struct Conversation<A> {
    agent: A,
    /// What the agent has not read yet.
    unsent: Vec<u8>,
    events: watch::Sender<Vec<Event>>,
}

impl<A: Agent> Conversation<A> {
    pub fn new(mut agent: A, setup: &Setup, events: watch::Sender<Vec<Event>>) -> Self {
        let first = agent.start(setup);
        let mut conversation = Self {
            agent,
            unsent: Vec::new(),
            events,
        };
        conversation.apply(first);
        conversation
    }

    /// Goes on until the agent is gone.
    pub async fn run(mut self, mut process: Process, streams: Streams, requests: Requests) {
        let mut output = BufReader::new(streams.output).split(b'\n');
        let stopped = self
            .pass_on(&mut process, streams.input, &mut output, requests)
            .await;
        let last = match self.finish(process, &mut output).await {
            Ok(_) if stopped => Event::Stopped,
            status => Event::Ended {
                status: status.map_or_else(|error| error.to_string(), |status| status.to_string()),
                errors: last_errors(streams.errors)
                    .await
                    .unwrap_or_else(|error| error.to_string()),
            },
        };
        self.events.send_modify(|events| events.push(last));
    }

    /// Returns true when somebody stops the agent, and false when it ends by itself.
    async fn pass_on(
        &mut self,
        process: &mut Process,
        mut input: pipe::Sender,
        output: &mut Output,
        mut requests: Requests,
    ) -> bool {
        loop {
            tokio::select! {
                line = next_line(output) => match line {
                    Some(line) => self.receive(&line),
                    None => return false,
                },
                request = requests.recv() => match request {
                    Some(Request::Send(message)) => {
                        let step = self.agent.send(&message);
                        self.apply(step);
                    }
                    // An agent that has failed in the meantime is reported as such.
                    Some(Request::Stop) | None => return process.is_running(),
                },
                written = input.write(&self.unsent), if !self.unsent.is_empty() => match written {
                    Ok(length) => drop(self.unsent.drain(..length)),
                    Err(_) => return false,
                },
                () = process.ended() => return false,
            }
        }
    }

    fn receive(&mut self, line: &[u8]) {
        let step = self.agent.receive(&String::from_utf8_lossy(line));
        self.apply(step);
    }

    fn apply(&mut self, step: Step) {
        for line in step.lines {
            self.unsent.extend_from_slice(line.as_bytes());
            self.unsent.push(b'\n');
        }
        if !step.events.is_empty() {
            self.events.send_modify(|events| events.extend(step.events));
        }
    }

    /// Stops the agent, and reads what it still has to say.
    async fn finish(&mut self, process: Process, output: &mut Output) -> io::Result<ExitStatus> {
        let mut stop = pin!(process.stop());
        let status = tokio::select! {
            status = &mut stop => status,
            () = self.read_rest(output) => stop.await,
        };
        let _ = timeout(REST_LIMIT, self.read_rest(output)).await;
        status
    }

    async fn read_rest(&mut self, output: &mut Output) {
        while let Some(line) = next_line(output).await {
            self.receive(&line);
        }
    }
}

/// Nothing is lost when the caller stops waiting, because the output keeps the part it has read.
async fn next_line(output: &mut Output) -> Option<Vec<u8>> {
    // Without a pause, an agent that never stops writing would hold up all other sessions.
    consume_budget().await;
    output.next_segment().await.ok().flatten()
}
