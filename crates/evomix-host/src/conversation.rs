mod answers;
mod delivery;

use std::collections::VecDeque;
use std::future::{pending, poll_fn};
use std::io;
use std::mem::take;
use std::path::Path;
use std::pin::{Pin, pin};
use std::task::Poll;
use std::time::Duration;

use evomix_protocol::Answer;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Split};
use tokio::net::unix::{OwnedWriteHalf, pipe};
use tokio::sync::{mpsc, oneshot};
use tokio::task::coop::consume_budget;
use tokio::time::{Instant, timeout_at};

use self::delivery::{Delivery, Reaction};
use crate::attachments::Files;
use crate::disk::{Disk, batch_deadline};
use crate::message::Message;
use crate::process::{Process, Streams};
use crate::running::{Over, Running};
use crate::server::Server;
use crate::session::{Unread, number_of};
use crate::store::Journal;
use crate::{
    Agent, AgentKind, AnswerError, Choices, ChooseError, Event, Part, SendError, Setup, Start,
};

/// For reading what is left in the pipe when the agent is gone. A program that the watcher could not
/// find may keep the pipe open.
const REST_LIMIT: Duration = Duration::from_secs(1);

/// How much of it is read at most. A pipe holds 64 KiB, so more than this comes only from a program
/// that never stops writing.
const REST_BYTES: usize = 256 * 1024;

/// How many lines go into one transaction at most.
const LINE_LIMIT: usize = 256;

#[derive(Debug)]
pub enum Request {
    Send {
        message: Message,
        answer: oneshot::Sender<Result<u64, SendError>>,
    },
    Choose {
        choices: Choices,
        answer: oneshot::Sender<Result<(), ChooseError>>,
    },
    /// An answer to the open request with this number. The reply says whether it is stored.
    Answer {
        number: u64,
        answer: Answer,
        reply: oneshot::Sender<Result<(), AnswerError>>,
    },
    Stop,
}

type Requests = mpsc::UnboundedReceiver<Request>;
type Output = Split<BufReader<pipe::Receiver>>;
type Looking = Pin<Box<dyn Future<Output = Vec<Vec<Part>>> + Send>>;

/// Connects the program of an agent with its session.
pub struct Conversation<A> {
    delivery: Delivery<A>,
    files: Files,
    /// The files of the next text, while somebody looks at them.
    looking: Option<Looking>,
    /// What the agent has not read yet.
    unsent: VecDeque<u8>,
    journal: Journal,
    /// Looks at the disk for the files that the agent asks to change.
    disk: Disk,
    /// The agent has to go, once everything is stored.
    must_stop: bool,
}

impl<A: Agent> Conversation<A> {
    /// Begins with the messages that the agent does not know. The journal has stored them already.
    pub fn new(agent: A, setup: &Setup, journal: Journal, unread: Unread, disk: Disk) -> Self {
        let mut conversation = Self {
            files: unread.files.clone(),
            looking: None,
            delivery: Delivery::new(agent, unread),
            unsent: VecDeque::new(),
            journal,
            disk,
            must_stop: false,
        };
        let first = conversation.delivery.start(setup);
        conversation.apply(first);
        conversation
    }

    /// Starts the agent, and goes on until it is gone. `start` finds what runs it, or says for people
    /// to read why there is none.
    pub async fn run(
        mut self,
        start: impl Future<Output = Result<Start, String>>,
        mut requests: Requests,
    ) {
        let last = match self.start(start, &mut requests).await {
            Ok((running, input, output)) => {
                vec![self.follow(running, input, output, requests).await]
            }
            Err(last) => last,
        };
        self.journal.end(last).await;
    }

    /// Fails with the last events of this run. Until what runs the agent is started, the run takes
    /// messages and can be stopped.
    async fn start(
        &mut self,
        start: impl Future<Output = Result<Start, String>>,
        requests: &mut Requests,
    ) -> Result<(Running, OwnedWriteHalf, pipe::Receiver), Vec<Event>> {
        let failed = |reason| vec![Event::Failed(reason), Event::Waiting];
        let mut start = pin!(start);
        while self.journal.record().await {
            tokio::select! {
                start = &mut start => {
                    let start = start.map_err(failed)?;
                    return Self::launch(start).await;
                }
                request = requests.recv() => match request {
                    Some(Request::Send { message, answer }) => self.send(message, answer).await,
                    Some(Request::Choose { choices, answer }) => self.choose(choices, answer).await,
                    Some(Request::Answer {
                        number,
                        answer,
                        reply,
                    }) => self.answer(number, answer, reply).await,
                    Some(Request::Stop) | None => return Err(vec![Event::Stopped]),
                },
            }
        }
        // Nothing can be stored any more.
        Err(Vec::new())
    }

    /// Starts the program or the server that `start` asks for.
    async fn launch(start: Start) -> Result<(Running, OwnedWriteHalf, pipe::Receiver), Vec<Event>> {
        let failed = |reason| vec![Event::Failed(reason), Event::Waiting];
        match start {
            Start::Program(command) => {
                // This takes a moment. Given up half way, it could leave the program running.
                let process = Process::start(&command).await;
                let program = Path::new(command.as_std().get_program());
                let reason = |error| failed(does_not_start(A::KIND, program, &error));
                let (
                    process,
                    Streams {
                        input,
                        output,
                        errors,
                    },
                ) = process.map_err(reason)?;
                let process = Box::new(process);
                Ok((Running::Program { process, errors }, input, output))
            }
            Start::Server(serve) => {
                let started = Server::start(serve);
                let (server, input, output) = started.map_err(|error| {
                    failed(format!("EvoMix cannot start {}.\n{error}", A::KIND.name()))
                })?;
                Ok((Running::Server(server), input, output))
            }
        }
    }

    /// Goes on until the agent is gone, and returns the last event.
    async fn follow(
        &mut self,
        mut running: Running,
        input: OwnedWriteHalf,
        output: pipe::Receiver,
        requests: Requests,
    ) -> Event {
        let mut output = BufReader::new(output).split(b'\n');
        let stopped = self
            .pass_on(&mut running, input, &mut output, requests)
            .await;
        let over = self.finish(running, &mut output).await;
        // An agent that had failed before it was stopped is reported as such.
        if stopped && over.clean {
            Event::Stopped
        } else {
            Event::Ended {
                status: over.status,
                errors: over.errors,
            }
        }
    }

    /// Returns true when the agent has to go, and false when it ends by itself or when its events
    /// cannot be stored.
    async fn pass_on(
        &mut self,
        running: &mut Running,
        mut input: OwnedWriteHalf,
        output: &mut Output,
        mut requests: Requests,
    ) -> bool {
        // What one turn of this loop has added is stored before the next one, so that nothing
        // reaches the agent ahead of the database.
        while self.journal.record().await {
            if self.must_stop {
                return true;
            }
            tokio::select! {
                lines = next_lines(output) => {
                    if lines.is_empty() {
                        return false;
                    }
                    self.receive(lines).await;
                }
                request = requests.recv() => match request {
                    Some(Request::Send { message, answer }) => self.send(message, answer).await,
                    Some(Request::Choose { choices, answer }) => self.choose(choices, answer).await,
                    Some(Request::Answer {
                        number,
                        answer,
                        reply,
                    }) => self.answer(number, answer, reply).await,
                    Some(Request::Stop) | None => {
                        // The agent still gets what it has not read, but nothing waits for that.
                        let mut unsent = take(&mut self.unsent);
                        tokio::spawn(async move { input.write_all_buf(&mut unsent).await });
                        return true;
                    }
                },
                files = found(&mut self.looking) => {
                    self.looking = None;
                    let reaction = self.delivery.found(files);
                    self.apply(reaction);
                }
                written = input.write_buf(&mut self.unsent), if !self.unsent.is_empty() => {
                    if written.is_err() {
                        return false;
                    }
                }
                () = running.ended() => return false,
            }
        }
        false
    }

    /// Stores a message for the agent, unless that has happened before.
    async fn send(&mut self, message: Message, answer: oneshot::Sender<Result<u64, SendError>>) {
        let accepted = self.accept(&message).await;
        let new = match &accepted {
            Ok(Some((number, true))) => Some(*number),
            _ => None,
        };
        // Without an answer, the sender waits for the end of this run and begins another one.
        self.must_stop |= matches!(accepted, Ok(None));
        if let Some(accepted) = accepted.transpose() {
            // The caller may have stopped waiting.
            let _ = answer.send(accepted.map(|(number, _)| number));
        }
        if let Some(number) = new {
            let reaction = self.delivery.message(number, message);
            self.apply(reaction);
        }
    }

    /// Stores a message if its identifier is new. Returns its number, and whether it is new. Returns
    /// nothing if the agent has to start again before the message.
    async fn accept(&mut self, message: &Message) -> Result<Option<(u64, bool)>, SendError> {
        if let Some(stored) = self.journal.known(&message.id).await? {
            let number = number_of(stored, &message.text, &message.names())?;
            return Ok(Some((number, false)));
        }
        if !self.delivery.takes_next()? {
            return Ok(None);
        }
        Ok(Some((self.journal.message(message.clone()).await?, true)))
    }

    /// Stores what a person has chosen for the next message.
    async fn choose(&mut self, choices: Choices, answer: oneshot::Sender<Result<(), ChooseError>>) {
        let chosen = self.keep(choices).await;
        // The caller may have stopped waiting.
        let _ = answer.send(chosen);
    }

    async fn keep(&mut self, choices: Choices) -> Result<(), ChooseError> {
        if self.delivery.is_at_work() {
            return Err(ChooseError::AtWork);
        }
        let (store, session) = (self.journal.store(), self.journal.session());
        store.choose(session, &choices).await?;
        let waits = self.delivery.choose(&choices);
        store.show_choices(session, choices, waits);
        Ok(())
    }

    /// Takes in what the agent wrote, line by line. The disk is looked at for the requests of each line
    /// before the line is taken in, so the lines keep their order. The lines that came together share
    /// one deadline for the disk.
    async fn receive(&mut self, lines: Vec<Vec<u8>>) {
        let deadline = batch_deadline();
        for line in lines {
            let step = self.delivery.parse(&String::from_utf8_lossy(&line));
            let checked = self.disk.check(&step, deadline).await;
            let reaction = self.delivery.take(step, checked);
            self.apply(reaction);
        }
    }

    fn apply(&mut self, reaction: Reaction) {
        for line in reaction.lines {
            self.unsent.extend(line.as_bytes());
            self.unsent.push_back(b'\n');
        }
        if reaction.choice_counts {
            self.journal.show_that_choice_counts();
        }
        if let Some(uses) = reaction.uses {
            self.journal.show_uses(*uses);
        }
        self.journal.add(reaction.events);
        if !reaction.wanted.is_empty() {
            let files = self.files.clone();
            self.looking = Some(Box::pin(files.choose(reaction.wanted)));
        }
        self.must_stop |= reaction.stop;
    }

    /// Waits until the agent is gone, and takes in what it still has to say.
    async fn finish(&mut self, running: Running, output: &mut Output) -> Over {
        let (process, errors) = match running {
            Running::Program { process, errors } => (process, errors),
            Running::Server(server) => return self.finish_server(server, output).await,
        };
        let mut stop = pin!(process.stop());
        // Only the reading may be cut short, because storing may not.
        let end = loop {
            tokio::select! {
                end = &mut stop => break end,
                lines = next_lines(output) => {
                    if lines.is_empty() {
                        break stop.await;
                    }
                    self.receive(lines).await;
                    self.journal.record().await;
                }
            }
        };
        // All of it is read before any of it is stored with the last event, so that a slow disk
        // cannot cut the reading short.
        self.receive(rest_of(output).await).await;
        Over::of_program(end, errors).await
    }

    /// A server is over when its output ends, so everything up to that end is read, without the
    /// limits that a program's output has.
    async fn finish_server(&mut self, server: Server, output: &mut Output) -> Over {
        loop {
            let lines = next_lines(output).await;
            if lines.is_empty() {
                break;
            }
            self.receive(lines).await;
            self.journal.record().await;
        }
        server.stop(A::KIND).await
    }
}

/// Waits for whoever looks at files, and for ever if nobody does.
async fn found(looking: &mut Option<Looking>) -> Vec<Vec<Part>> {
    match looking {
        Some(files) => files.await,
        None => pending().await,
    }
}

/// What a person reads when a program was found and cannot be used.
pub fn does_not_start(agent: AgentKind, program: &Path, reason: &io::Error) -> String {
    let (name, program) = (agent.name(), program.display());
    format!("{name} does not start.\n{program}: {reason}")
}

/// Reads what an agent that is gone has left.
async fn rest_of(output: &mut Output) -> Vec<Vec<u8>> {
    let deadline = Instant::now() + REST_LIMIT;
    let mut rest: Vec<Vec<u8>> = Vec::new();
    let mut length = 0;
    // A program that never stops writing keeps each read from waiting, which is the only time that
    // `timeout_at` looks at the clock.
    while length < REST_BYTES
        && Instant::now() < deadline
        && let Ok(lines) = timeout_at(deadline, next_lines(output)).await
        && !lines.is_empty()
    {
        // The first line of all can have been half read before, however long it is.
        let counted = lines.iter().skip(usize::from(rest.is_empty()));
        length += counted.map(|line| line.len() + 1).sum::<usize>();
        rest.extend(lines);
    }
    rest
}

/// Waits for a line, and takes those that have arrived with it. Returns none at the end of the
/// output. Nothing is lost when the caller stops waiting, because the output keeps what it has read.
async fn next_lines(output: &mut Output) -> Vec<Vec<u8>> {
    // Without a pause, an agent that never stops writing would hold up all other sessions.
    consume_budget().await;
    let mut lines = Vec::new();
    poll_fn(|context| {
        while lines.len() < LINE_LIMIT {
            match Pin::new(&mut *output).poll_next_segment(context) {
                Poll::Ready(Ok(Some(line))) => lines.push(line),
                Poll::Pending if lines.is_empty() => return Poll::Pending,
                _ => break,
            }
        }
        Poll::Ready(())
    })
    .await;
    lines
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;

    use super::*;

    #[tokio::test]
    async fn a_long_line_does_not_crowd_out_the_lines_after_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut sender, receiver) = pipe::pipe()?;
        let mut output = BufReader::new(receiver).split(b'\n');
        let written = format!("{}\n{}", "x".repeat(2 * REST_BYTES), "y\n".repeat(1000));
        let writer = tokio::spawn(async move { sender.write_all(written.as_bytes()).await });

        let rest = rest_of(&mut output).await;

        writer.await??;
        assert_eq!(rest.len(), 1001);
        Ok(())
    }
}
