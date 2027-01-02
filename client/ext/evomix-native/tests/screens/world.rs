use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use evomix_host::{
    AgentKind, Choices, Host, MessageId, NewSession, SessionId, SessionState, SessionSummary,
};
use evomix_native::LoginShell;
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, compile_tsx};
use tempfile::TempDir;
use tokio::runtime::Builder;

use crate::TestResult;
use crate::stand_in::{programs, write_shell};

/// One person's Mac: a folder for the data of EvoMix, one for Codex, a project, and a login shell.
pub struct World(TempDir);

impl World {
    /// The shell finds only the stand-in for Codex, and also sets these variables.
    pub fn new(variables: &[(&str, &str)]) -> io::Result<Self> {
        let world = Self(tempfile::tempdir()?);
        for name in ["data", "codex-home", "web-shop"] {
            fs::create_dir(world.0.path().join(name))?;
        }
        world.set_shell(&programs(), variables)?;
        Ok(world)
    }

    /// From now on, the shell finds only the programs in this folder, and sets these variables.
    pub fn set_shell(&self, programs: &Path, variables: &[(&str, &str)]) -> io::Result<()> {
        let home = self.0.path().join("codex-home").display().to_string();
        let variables = [&[("CODEX_HOME", home.as_str())], variables].concat();
        write_shell(&self.shell(), programs, &variables)
    }

    /// From now on, the shell ends with this status before it says anything.
    pub fn break_shell(&self, status: u8) -> io::Result<()> {
        fs::write(
            self.0.path().join("shell.variables"),
            format!("exit {status}\n"),
        )
    }

    /// The parameters with which the stand-in has opened its conversations, a line of JSON for each.
    pub fn opened(&self) -> io::Result<String> {
        fs::read_to_string(self.0.path().join("codex-home/opened"))
    }

    /// What the stand-in has asked and heard, a line for each answer.
    pub fn answers(&self) -> io::Result<String> {
        fs::read_to_string(self.0.path().join("codex-home/answers"))
    }

    /// The process of the stand-in that has started last.
    pub fn last_agent(&self) -> TestResult<String> {
        let starts = fs::read_to_string(self.0.path().join("codex-home/starts"))?;
        let last = starts
            .lines()
            .last()
            .and_then(|line| line.split(' ').next());
        Ok(last.ok_or("no agent has started")?.to_owned())
    }

    /// What the stand-in knows of the person's only session, a line of JSON for each text.
    pub fn known(&self) -> io::Result<String> {
        let mut threads = fs::read_dir(self.0.path().join("codex-home/threads"))?;
        let thread = threads.next().ok_or(io::ErrorKind::NotFound)??;
        fs::read_to_string(thread.path())
    }

    /// The same Mac after a power failure at this moment, with the project of this one.
    pub fn after_power_failure(&self) -> io::Result<Self> {
        let later = Self::new(&[])?;
        for file in fs::read_dir(self.0.path().join("data"))? {
            let file = file?;
            fs::copy(
                file.path(),
                later.0.path().join("data").join(file.file_name()),
            )?;
        }
        Ok(later)
    }

    pub fn database(&self) -> PathBuf {
        self.0.path().join("data/sessions.db")
    }

    /// A folder for agents to work in.
    pub fn project(&self) -> PathBuf {
        self.0.path().join("web-shop")
    }

    fn shell(&self) -> PathBuf {
        self.0.path().join("shell")
    }

    /// Opens the app. When the one before is gone, this is the next start.
    pub fn start(&self) -> Result<Headless, String> {
        let sets = vec![nsh_base::registry(), evomix_native::registry()];
        let app = compile_tsx("../../App.tsx", &sets)?;
        let mut config = EngineConfig {
            ui_sets: sets,
            data_dir: Some(self.0.path().join("data")),
            ..EngineConfig::new(app)
        };
        // Otherwise the app is on an iPhone, which has no windows.
        config.environment.os = Os::MacOs;
        config.context = config.context.with(LoginShell(self.shell()));
        Headless::start(config).map_err(|error| error.to_string())
    }

    /// An earlier run of the app, in which an agent did this in the project. It ends with the app.
    pub fn work_before(&self, text: &str) -> TestResult {
        let work = async {
            let host = Host::open(&self.database(), &self.shell()).await?;
            host.trust(&self.project()).await?;
            let new = NewSession {
                id: SessionId(text.to_owned()),
                agent: AgentKind::Codex,
                folder: self.project(),
                choices: Choices::default(),
                message: MessageId(text.to_owned()),
                text: text.to_owned(),
                attachments: Vec::new(),
            };
            host.start(new).await?;
            let mut revision = 0;
            loop {
                let changed = host.sessions_after(revision).await;
                revision = changed
                    .iter()
                    .map(|session| session.revision)
                    .max()
                    .unwrap_or(1);
                let has_ended = |session: &SessionSummary| {
                    session.id.0 == text && session.state != SessionState::Working
                };
                if changed.iter().any(has_ended) {
                    break;
                }
            }
            host.close().await;
            TestResult::Ok(())
        };
        let runtime = Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(async { tokio::time::timeout(PATIENCE, work).await })?
    }
}

/// Longer than the tools wait by themselves, because GitHub's machines can be slow.
pub const PATIENCE: Duration = Duration::from_secs(60);

pub trait Patient {
    /// Fails if this does not show within a minute.
    fn expect(&mut self, selector: &str) -> Result<(), String>;
}

impl Patient for Headless {
    fn expect(&mut self, selector: &str) -> Result<(), String> {
        self.wait_for_within(selector, PATIENCE)
    }
}
