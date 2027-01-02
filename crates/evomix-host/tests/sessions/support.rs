use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use evomix_host::{
    AgentKind, Choices, Event, Host, MessageId, NewSession, SendError, SessionId, SessionState,
};
use serde_json::Value;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};
use tempfile::TempDir;
use tokio::time::timeout;

use crate::TestResult;
use crate::stand_in::{programs, write_shell};

/// Fails a test that would otherwise wait forever.
pub async fn in_time<T>(work: impl Future<Output = T>) -> TestResult<T> {
    let result = timeout(Duration::from_secs(60), work).await;
    Ok(result.map_err(|_| "no result within a minute")?)
}

/// The computer of one person: a folder for the data of EvoMix, one for Codex, a project, and a login
/// shell.
pub struct Computer {
    pub folder: PathBuf,
    _temporary: Option<TempDir>,
}

impl Computer {
    /// The shell finds only the stand-in for Codex, and also sets these variables.
    pub fn new(variables: &[(&str, &str)]) -> TestResult<Self> {
        let temporary = tempfile::tempdir()?;
        let computer = Self {
            folder: temporary.path().to_owned(),
            _temporary: Some(temporary),
        };
        fs::create_dir(computer.data())?;
        fs::create_dir(computer.codex_home())?;
        fs::create_dir(computer.project())?;
        computer.change_shell(&programs(), variables)?;
        Ok(computer)
    }

    /// The computer that another process has made in this folder.
    pub fn of(folder: PathBuf) -> Self {
        Self {
            folder,
            _temporary: None,
        }
    }

    pub fn change_shell(&self, programs: &Path, variables: &[(&str, &str)]) -> TestResult {
        let home = self.codex_home().display().to_string();
        let variables = [&[("CODEX_HOME", home.as_str())], variables].concat();
        Ok(write_shell(&self.shell(), programs, &variables)?)
    }

    pub async fn host(&self) -> TestResult<Host> {
        self.host_with(&self.shell()).await
    }

    pub async fn host_with(&self, shell: &Path) -> TestResult<Host> {
        Ok(Host::open(&self.data().join("sessions.db"), shell).await?)
    }

    pub fn data(&self) -> PathBuf {
        self.folder.join("data")
    }

    pub fn shell(&self) -> PathBuf {
        self.folder.join("shell")
    }

    /// A folder for agents to work in.
    pub fn project(&self) -> PathBuf {
        self.folder.join("web-shop")
    }

    /// A host that may start agents in the project.
    pub async fn trusting_host(&self) -> TestResult<Host> {
        let host = self.host().await?;
        host.trust(&self.project()).await?;
        Ok(host)
    }

    /// A session in the project. Its identifier is also that of its first message.
    pub fn session(&self, id: &str, text: &str) -> NewSession {
        NewSession {
            id: SessionId(id.to_owned()),
            agent: AgentKind::Codex,
            folder: self.project(),
            choices: Choices {
                model: Some("gpt-small".to_owned()),
                ..Choices::default()
            },
            message: MessageId(id.to_owned()),
            text: text.to_owned(),
            attachments: Vec::new(),
        }
    }

    pub fn codex_home(&self) -> PathBuf {
        self.folder.join("codex-home")
    }

    /// The lines of a file that the stand-in has written.
    fn lines(&self, name: &str) -> TestResult<Vec<String>> {
        match fs::read_to_string(self.codex_home().join(name)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            text => Ok(text?.lines().map(ToOwned::to_owned).collect()),
        }
    }

    /// Each line of a file as JSON.
    fn values_in(&self, name: &str) -> TestResult<Vec<Value>> {
        let value = |line: &String| Ok(serde_json::from_str(line)?);
        self.lines(name)?.iter().map(value).collect()
    }

    /// How each conversation of the stand-in was opened: the method, its name if it was there
    /// already, and the model.
    pub fn opened(&self) -> TestResult<Vec<(String, Option<String>, String)>> {
        let text = |value: &Value| value.as_str().map(ToOwned::to_owned);
        let folder = self.project().canonicalize()?;
        let opened = self.values_in("opened")?.into_iter().map(|opened| {
            let method = text(&opened["method"]).unwrap_or_default();
            // With a folder, Codex would note for a new one that the person trusts it.
            let named = (method == "thread/resume").then_some(&*folder);
            assert_eq!(opened["cwd"].as_str(), named.and_then(Path::to_str));
            let model = text(&opened["model"]).unwrap_or_default();
            (method, text(&opened["threadId"]), model)
        });
        Ok(opened.collect())
    }

    /// For each opened conversation: when Codex has to ask, what its sandbox allows, and whom it asks.
    pub fn modes(&self) -> TestResult<Vec<Value>> {
        let names = ["approvalPolicy", "sandbox", "approvalsReviewer"];
        let mode = |opened: Value| names.iter().map(|name| opened[name].clone()).collect();
        Ok(self.values_in("opened")?.into_iter().map(mode).collect())
    }

    /// What the stand-in got for each text.
    pub fn inputs(&self) -> TestResult<Vec<Value>> {
        self.values_in("inputs")
    }

    /// What each text came with.
    pub fn values(&self) -> TestResult<Vec<Values>> {
        let starts = self.starts()?;
        let value = |value: Value| -> TestResult<_> {
            let mut started = starts.iter().map(|(process, _)| *process);
            let start = started.position(|process| value["process"] == process);
            let text = |name: &str| value[name].as_str().map(ToOwned::to_owned);
            Ok((start.ok_or("no start")?, text("model"), text("effort")))
        };
        self.values_in("values")?.into_iter().map(value).collect()
    }

    /// The texts that a conversation of the stand-in has.
    pub fn known(&self, thread: &str) -> TestResult<Vec<String>> {
        let text = |line: &String| -> TestResult<String> {
            let [text] = serde_json::from_str::<[String; 1]>(line)?;
            Ok(text)
        };
        self.lines(&format!("threads/{thread}"))?
            .iter()
            .map(text)
            .collect()
    }

    /// Each start of the stand-in as an app server: its process, and the folder that it ran in.
    pub fn starts(&self) -> TestResult<Vec<(u32, PathBuf)>> {
        let start = |line: &String| -> TestResult<(u32, PathBuf)> {
            let (process, folder) = line.split_once(' ').ok_or("there is no folder")?;
            Ok((process.parse()?, folder.into()))
        };
        self.lines("starts")?.iter().map(start).collect()
    }

    /// The conversation that the first stand-in has begun.
    pub fn first_thread(&self) -> TestResult<String> {
        let starts = self.starts()?;
        let (process, _) = starts.first().ok_or("nothing was started")?;
        Ok(format!("thread-{process}"))
    }

    /// Fails if a stand-in that was an app server is still there.
    pub fn assert_nothing_runs(&self) -> TestResult {
        for (process, _) in self.starts()? {
            let mut command = std::process::Command::new("ps");
            let found = command.args(["-p", &process.to_string()]).output()?;
            assert!(!found.status.success(), "{process} is still running");
        }
        Ok(())
    }
}

/// Which start of the stand-in got a text, the model, and the effort.
pub type Values = (usize, Option<String>, Option<String>);

/// Runs statements in the database behind the back of the host.
pub async fn run_sql(computer: &Computer, statements: &'static str) -> TestResult {
    let database = computer.data().join("sessions.db");
    let options = SqliteConnectOptions::new().filename(database);
    let mut connection = options.connect().await?;
    sqlx::raw_sql(statements).execute(&mut connection).await?;
    connection.close().await?;
    Ok(())
}

/// Sends a message whose identifier is its text.
pub async fn say(host: &Host, session: &SessionId, text: &str) -> TestResult<u64> {
    Ok(send(host, session, text, text).await??)
}

pub async fn send(
    host: &Host,
    session: &SessionId,
    id: &str,
    text: &str,
) -> TestResult<Result<u64, SendError>> {
    send_with(host, session, id, text, &[]).await
}

pub async fn send_with(
    host: &Host,
    session: &SessionId,
    id: &str,
    text: &str,
    attachments: &[String],
) -> TestResult<Result<u64, SendError>> {
    in_time(host.send(session, MessageId(id.to_owned()), text, attachments)).await
}

/// Every event of a session until it is in this state, with or without its agent. Messages are
/// `Text` with a leading `> `, so that a test can write them down.
pub async fn events_until(
    host: &Host,
    session: &SessionId,
    state: SessionState,
    running: bool,
) -> TestResult<Vec<Event>> {
    until(host, session, state, running).await?;
    let events = in_time(host.events_after(session, 0)).await??;
    let numbers = events.iter().map(|entry| entry.number);
    assert!(numbers.eq(1..=events.len() as u64), "{events:?}");
    let shown = events.into_iter().map(|entry| match entry.event {
        Event::Message { text, .. } => said(&text),
        event => event,
    });
    Ok(shown.collect())
}

/// Waits until the list shows this session in this state, with or without its agent.
pub async fn until(
    host: &Host,
    session: &SessionId,
    state: SessionState,
    running: bool,
) -> TestResult {
    let search = async {
        let mut revision = 0;
        loop {
            for summary in host.sessions_after(revision).await {
                revision = revision.max(summary.revision);
                if summary.id == *session && (summary.state, summary.running) == (state, running) {
                    return;
                }
            }
        }
    };
    in_time(search).await
}

/// Waits until this has happened.
pub async fn until_event(host: &Host, session: &SessionId, event: &Event) -> TestResult {
    let search = async {
        let mut last = 0;
        loop {
            let events = host.events_after(session, last).await?;
            last = events.last().map_or(last, |entry| entry.number);
            if events.iter().any(|entry| entry.event == *event) {
                return TestResult::Ok(());
            }
        }
    };
    in_time(search).await?
}

/// How the stand-in opens a conversation that has this name already, or a new one.
pub fn opened(thread: Option<&str>) -> (String, Option<String>, String) {
    let method = thread.map_or("thread/start", |_| "thread/resume");
    let model = "gpt-small".to_owned();
    (method.to_owned(), thread.map(ToOwned::to_owned), model)
}

/// A message from a person.
pub fn said(text: &str) -> Event {
    Event::Text(format!("> {text}"))
}

pub fn text(text: &str) -> Event {
    Event::Text(text.to_owned())
}

pub fn failed(reason: &str) -> Event {
    Event::Failed(reason.to_owned())
}

pub fn taken(through: u64) -> Event {
    Event::Taken { through }
}
