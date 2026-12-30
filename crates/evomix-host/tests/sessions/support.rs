use std::fs;
use std::path::{Path, PathBuf};

use evomix_host::Host;
use tempfile::TempDir;

use crate::TestResult;
use crate::stand_in::{programs, write_shell};

/// The computer of one person: a folder for the data of EvoMix, one for Codex, and a login shell.
pub struct Computer(TempDir);

impl Computer {
    /// The shell finds only the stand-in for Codex, and also sets these variables.
    pub fn new(variables: &[(&str, &str)]) -> TestResult<Self> {
        let computer = Self(tempfile::tempdir()?);
        fs::create_dir(computer.data())?;
        fs::create_dir(computer.codex_home())?;
        computer.change_shell(&programs(), variables)?;
        Ok(computer)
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
        self.0.path().join("data")
    }

    pub fn shell(&self) -> PathBuf {
        self.0.path().join("shell")
    }

    fn codex_home(&self) -> PathBuf {
        self.0.path().join("codex-home")
    }

    /// Each start of the stand-in as an app server: its process, and the folder that it ran in.
    pub fn starts(&self) -> TestResult<Vec<(u32, PathBuf)>> {
        let starts = match fs::read_to_string(self.codex_home().join("starts")) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            starts => starts?,
        };
        let start = |line: &str| -> TestResult<(u32, PathBuf)> {
            let (process, folder) = line.split_once(' ').ok_or("there is no folder")?;
            Ok((process.parse()?, folder.into()))
        };
        starts.lines().map(start).collect()
    }
}
