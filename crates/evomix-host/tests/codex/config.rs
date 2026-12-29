//! What a real Codex makes of the arguments that `Codex` gives it. It needs no login and uses no
//! tokens, so a folder of its own keeps it away from the person's configuration.

use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use evomix_host::{Agent, Codex, CodexSettings, Setup};
use serde_json::{Value, json};

use crate::TestResult;

/// The response with this identifier. A Codex that never answers fails the test.
fn answer_to(id: u64, output: ChildStdout) -> TestResult<Value> {
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        let lines = BufReader::new(output).lines();
        lines
            .map_while(Result::ok)
            .try_for_each(|line| sender.send(line))
    });
    loop {
        let line = lines.recv_timeout(Duration::from_secs(60))?;
        let message: Value = serde_json::from_str(&line)?;
        if message["id"] == id {
            return Ok(message);
        }
    }
}

/// The `shell_environment_policy` that applies when `codex` runs with these arguments.
fn effective_policy(folder: &std::path::Path, arguments: Vec<String>) -> TestResult<Value> {
    let path = std::env::var_os("PATH").ok_or("PATH is not set")?;
    let mut codex = Command::new("codex")
        .args(arguments)
        .env_clear()
        .envs([("PATH", path.as_os_str())])
        .env("HOME", folder)
        .env("CODEX_HOME", folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = codex.stdin.take().ok_or("no input")?;
    let output = codex.stdout.take().ok_or("no output")?;
    let client = json!({"name": "evomix", "title": "EvoMix", "version": "0.1.0"});
    let requests = [
        json!({"id": 1, "method": "initialize", "params": {"clientInfo": client}}),
        json!({"method": "initialized"}),
        json!({"id": 2, "method": "config/read", "params": {}}),
    ];
    for request in requests {
        writeln!(input, "{request}")?;
    }
    let policy = answer_to(2, output);
    // A Codex that never answers is stopped, so that the test fails instead of waiting forever.
    codex.kill()?;
    codex.wait()?;
    Ok(policy?["result"]["config"]["shell_environment_policy"].clone())
}

/// Runs with the installed Codex: `cargo test -p evomix-host --test codex -- --ignored`
#[test]
#[ignore = "needs Codex"]
fn a_restricted_policy_still_gets_the_marks() -> TestResult {
    let folder = tempfile::tempdir()?;
    let restricted = "[shell_environment_policy]\ninherit = \"core\"\n";
    std::fs::write(folder.path().join("config.toml"), restricted)?;
    let codex = Codex::new(CodexSettings::default());
    let setup = Setup {
        folder: folder.path().into(),
        resume: None,
    };
    let variables = [
        ("EVOMIX_SESSION", "1-0-2"),
        ("EVOMIX_SESSION_CHECK", "1-0-2"),
    ];
    let mut arguments = codex.arguments(&setup);
    arguments.extend(codex.arguments_to_pass_on(&variables));

    let policy = effective_policy(folder.path(), arguments)?;

    assert_eq!(policy["inherit"], "core");
    let set = json!({"EVOMIX_SESSION": "1-0-2", "EVOMIX_SESSION_CHECK": "1-0-2"});
    assert_eq!(policy["set"], set);
    Ok(())
}
