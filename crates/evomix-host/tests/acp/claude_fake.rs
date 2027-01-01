//! A fake `claude` on a real terminal, with the record of how it was started.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use evomix_host::acp::AcpServerConfig;
use evomix_host::{ClaudeCodeDriver as ClaudeCode, Environment};
use serde_json::Value;
use tempfile::TempDir;
use tokio::process::Command;
use tokio::time::sleep;

use crate::TestResult;
use crate::wire_harness::WireClient;

/// How long a test waits for an answer that depends on a real program starting; CI machines are slow.
pub(crate) const ANSWER: Duration = Duration::from_secs(30);

/// Sends one request and waits up to [`ANSWER`] for its response frame.
pub(crate) async fn call(client: &WireClient, method: &str, params: Value) -> TestResult<Value> {
    client
        .start_call(method, params)
        .await?
        .wait_within(ANSWER)
        .await
}

/// The settings file the fake `claude` was started with.
pub(crate) fn settings_path(start: &Value) -> &str {
    start["options"]["settings"].as_str().unwrap_or_default()
}

/// The `error.data.kind` of a failed reply, if it carries one.
pub(crate) fn error_kind(reply: &Value) -> Option<&str> {
    reply.pointer("/error/data/kind").and_then(Value::as_str)
}

pub(crate) fn error_message(reply: &Value) -> &str {
    reply
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub(crate) fn new_session(cwd: &str) -> Value {
    serde_json::json!({"cwd": cwd, "mcpServers": []})
}

/// The three variables the product must never set; a test environment leaves them out.
pub(crate) const NOT_SET_BY_PRODUCT: [&str; 3] = [
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL",
    "DISABLE_AUTOUPDATER",
];

pub(crate) fn programs() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "acp", "programs"]
        .iter()
        .collect()
}

/// Server settings for driver tests: the driver's own deadlines decide, the server only guards.
pub(crate) fn config() -> AcpServerConfig {
    AcpServerConfig {
        session_ready_timeout: Duration::from_secs(30),
        cancel_fallback: Duration::from_secs(10),
        ..AcpServerConfig::default()
    }
}

/// A fake `claude` in a folder of its own, with a record of what it was asked to do.
pub(crate) struct FakeClaude {
    pub(crate) dir: TempDir,
    pub(crate) record: PathBuf,
    pub(crate) transcripts: PathBuf,
}

impl FakeClaude {
    pub(crate) fn new() -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        let record = dir.path().join("record.jsonl");
        let transcripts = dir.path().join("transcripts");
        std::fs::create_dir(&transcripts)?;
        Ok(Self {
            dir,
            record,
            transcripts,
        })
    }

    pub(crate) fn cwd(&self) -> TestResult<&str> {
        self.dir
            .path()
            .to_str()
            .ok_or_else(|| "the test folder is not UTF-8".into())
    }

    /// The variables `claude` runs with: the test's own, with the fake first on the PATH and
    /// without the Claude Code variables of the runner, which a test sets itself when it needs one.
    pub(crate) fn environment_with(&self, extra: &[(&str, &str)]) -> Environment {
        let path = format!(
            "{}:{}",
            programs().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut variables: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter(|(name, _)| {
                let Some(name) = name.to_str() else {
                    return true;
                };
                name != "PATH"
                    && name != "CLAUDECODE"
                    && !name.starts_with("CLAUDE_CODE_")
                    && !NOT_SET_BY_PRODUCT.contains(&name)
            })
            .collect();
        variables.push(("PATH".into(), path.into()));
        variables.push((
            "FAKE_CLAUDE_RECORD".into(),
            self.record.to_string_lossy().into_owned().into(),
        ));
        variables.push((
            "FAKE_CLAUDE_TRANSCRIPT_DIR".into(),
            self.transcripts.to_string_lossy().into_owned().into(),
        ));
        variables.push((
            "FAKE_CLAUDE_RELEASE".into(),
            self.dir
                .path()
                .join("release")
                .to_string_lossy()
                .into_owned()
                .into(),
        ));
        for (name, value) in extra {
            variables.push(((*name).into(), (*value).into()));
        }
        variables.into_iter().collect()
    }

    /// A driver with the default readiness timeout.
    pub(crate) fn driver(&self) -> Arc<ClaudeCode> {
        self.driver_with(&[])
    }

    /// A driver whose `claude` runs with `extra` variables.
    pub(crate) fn driver_with(&self, extra: &[(&str, &str)]) -> Arc<ClaudeCode> {
        Arc::new(ClaudeCode::new(self.environment_with(extra)))
    }

    /// A driver that gives up on readiness after `timeout`.
    pub(crate) fn driver_waiting(
        &self,
        extra: &[(&str, &str)],
        timeout: Duration,
    ) -> Arc<ClaudeCode> {
        Arc::new(ClaudeCode::with_ready_timeout(
            self.environment_with(extra),
            timeout,
        ))
    }

    /// Every record line the fake has written so far.
    pub(crate) fn recorded(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(&self.record).unwrap_or_default();
        text.lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    pub(crate) fn events(&self, name: &str) -> Vec<Value> {
        self.recorded()
            .into_iter()
            .filter(|entry| entry["event"] == name)
            .collect()
    }

    /// Lets the fake go on where it waits for the test, so a later step cannot race a slow machine.
    pub(crate) fn release(&self) -> TestResult {
        std::fs::write(self.dir.path().join("release"), b"go")?;
        Ok(())
    }

    /// Waits until the fake has recorded that it reported `state=idle`.
    pub(crate) async fn wait_ready(&self) -> TestResult {
        self.wait_recorded("ready").await
    }

    /// Waits until the fake has recorded an event named `name`.
    pub(crate) async fn wait_recorded(&self, name: &str) -> TestResult {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.events(name).is_empty() {
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("the fake never recorded {name}").into());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        Ok(())
    }

    /// The process number of the watcher that started the fake.
    pub(crate) fn parent_pid(&self) -> TestResult<u32> {
        let start = self.events("start");
        let pid = start
            .first()
            .and_then(|entry| entry["parent"].as_u64())
            .ok_or("the fake claude never started")?;
        Ok(u32::try_from(pid)?)
    }

    /// The process number the fake wrote down when it started.
    pub(crate) fn pid(&self) -> TestResult<u32> {
        let start = self.events("start");
        let pid = start
            .first()
            .and_then(|entry| entry["pid"].as_u64())
            .ok_or("the fake claude never started")?;
        Ok(u32::try_from(pid)?)
    }
}

/// Whether a process with this number still runs; a zombie counts as gone.
pub(crate) async fn is_running(pid: u32) -> TestResult<bool> {
    let output = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .await?;
    let state = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok(!state.is_empty() && !state.starts_with('Z'))
}

/// Waits up to `within` for the process to be gone.
pub(crate) async fn gone_within(pid: u32, within: Duration) -> TestResult<bool> {
    let deadline = tokio::time::Instant::now() + within;
    while is_running(pid).await? {
        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }
        sleep(Duration::from_millis(25)).await;
    }
    Ok(true)
}
