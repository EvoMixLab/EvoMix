use std::path::PathBuf;
use std::{fmt, io};

use tokio::sync::{mpsc, watch};

use crate::conversation::{Conversation, Request};
use crate::process::{Mark, Process};
use crate::{Agent, Program, Setup};

/// Something that happened in a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The agent can work. The identifier resumes this session later.
    Ready { session: String },
    /// A piece of the agent's answer.
    Text(String),
    /// The agent started to use a tool, such as a command.
    ToolStarted {
        id: String,
        tool: String,
        input: String,
    },
    /// What the tool of the same identifier returned.
    ToolFinished {
        id: String,
        output: String,
        failed: bool,
    },
    /// The agent changed this file.
    FileChanged { path: PathBuf },
    /// The tokens that the agent used since the previous such event.
    Usage {
        input_tokens: u64,
        output_tokens: u64,
    },
    /// The agent reported an error, and the session goes on.
    Failed(String),
    /// The agent has finished and waits for the next message.
    Waiting,
    /// Somebody stopped the agent, and nothing that it started could be found afterwards. This is the
    /// last event.
    Stopped,
    /// The agent ended by itself, or it could not be stopped cleanly. This is the last event.
    Ended { status: String, errors: String },
}

/// A running agent. It stops when somebody stops it, or when nobody holds its session any more.
#[derive(Clone)]
pub struct Session {
    requests: mpsc::UnboundedSender<Request>,
    events: watch::Receiver<Vec<Event>>,
}

impl Session {
    /// Starts an agent in the current tokio runtime, which then runs the session.
    pub async fn start<A: Agent>(
        agent: A,
        program: &Program,
        setup: &Setup,
    ) -> Result<Self, StartError> {
        // The system would report a wrong folder as if the program was missing.
        if let Err(reason) = tokio::fs::read_dir(&setup.folder).await {
            let path = setup.folder.clone();
            return Err(StartError::Folder { path, reason });
        }
        let mark = Mark::unique();
        let mut command = program.command();
        command
            .args(agent.arguments(setup))
            .args(agent.arguments_to_pass_on(&mark.variables()))
            .current_dir(&setup.folder);
        let started = Process::start(command, &mark).await;
        let (process, streams) = started.map_err(|reason| {
            let path = program.path.clone();
            StartError::Program { path, reason }
        })?;
        let (requests, request_queue) = mpsc::unbounded_channel();
        let (events, event_list) = watch::channel(Vec::new());
        let conversation = Conversation::new(agent, setup, events);
        tokio::spawn(conversation.run(process, streams, request_queue));
        Ok(Self {
            requests,
            events: event_list,
        })
    }

    /// Hands a message over. The events tell what the agent does with it.
    pub fn send(&self, message: &str) -> Result<(), SessionOver> {
        let request = Request::Send(message.to_owned());
        self.requests.send(request).map_err(|_| SessionOver)
    }

    /// Returns after the last event.
    pub async fn stop(&self) {
        let _ = self.requests.send(Request::Stop);
        let mut events = self.events.clone();
        while events.changed().await.is_ok() {}
    }

    /// Waits for events with a higher number than this. There are none after the last event.
    pub async fn events_after(&self, number: usize) -> Vec<Event> {
        let mut events = self.events.clone();
        let _ = events.wait_for(|events| events.len() > number).await;
        let events = events.borrow();
        events.get(number..).unwrap_or_default().to_vec()
    }
}

/// Leaves out what was said, because it can hold secrets.
impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let events = self.events.borrow().len();
        let mut session = formatter.debug_struct("Session");
        session.field("events", &events).finish_non_exhaustive()
    }
}

/// Why an agent cannot start.
#[derive(Debug)]
pub enum StartError {
    /// The folder that it should work in cannot be opened.
    Folder {
        path: PathBuf,
        reason: io::Error,
    },
    Program {
        path: PathBuf,
        reason: io::Error,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (action, path, reason) = match self {
            Self::Folder { path, reason } => ("open the folder", path, reason),
            Self::Program { path, reason } => ("start", path, reason),
        };
        write!(formatter, "cannot {action} {}: {reason}", path.display())
    }
}

impl std::error::Error for StartError {}

/// The agent has stopped, so nobody reads the message.
#[derive(Debug)]
pub struct SessionOver;

impl fmt::Display for SessionOver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the session is over")
    }
}

impl std::error::Error for SessionOver {}
