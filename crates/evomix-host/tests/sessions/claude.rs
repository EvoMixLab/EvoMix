//! The host starts Claude Code: a real `claude` program behind the bridge and the ACP server, with
//! the fake program of the driver tests in its place.

use std::fs;
use std::path::{Path, PathBuf};

use evomix_host::{AgentKind, Event, Host, NewSession, SessionState};
use serde_json::Value;

use crate::TestResult;
use crate::stand_in::programs;
use crate::support::{Computer, events_until, said, say, taken, text};

/// The folder with the fake `claude` program of the driver tests.
fn fake_programs() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "acp", "programs"]
        .iter()
        .collect()
}

/// The fake `claude` of one computer: its program first in the PATH, with a home folder, a
/// transcript folder and a record of what it was asked to do.
pub struct Fake {
    pub computer: Computer,
    pub home: PathBuf,
    transcripts: PathBuf,
    record: PathBuf,
}

impl Fake {
    pub fn new(variables: &[(&str, &str)]) -> TestResult<Self> {
        let computer = Computer::new(&[])?;
        let folder = computer.folder.join("claude");
        let (bin, home, transcripts) = (folder.join("bin"), folder.join("home"), folder.join("t"));
        for folder in [&bin, &home, &transcripts] {
            fs::create_dir_all(folder)?;
        }
        for name in [
            "claude",
            "FakeClaude.pm",
            "claude_keys.pl",
            "claude_asks.pl",
        ] {
            fs::copy(fake_programs().join(name), bin.join(name))?;
        }
        let record = folder.join("record.jsonl");
        let release = folder.join("release");
        fs::write(home.join(".claude.json"), "{}")?;
        let text = |path: &Path| path.display().to_string();
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let mut all = vec![
            ("HOME", text(&home)),
            ("PATH", path),
            ("FAKE_CLAUDE_RECORD", text(&record)),
            ("FAKE_CLAUDE_TRANSCRIPT_DIR", text(&transcripts)),
            ("FAKE_CLAUDE_RELEASE", text(&release)),
        ];
        all.extend(
            variables
                .iter()
                .map(|(name, value)| (*name, (*value).to_owned())),
        );
        let all: Vec<(&str, &str)> = all.iter().map(|(n, v)| (*n, v.as_str())).collect();
        computer.change_shell(&programs(), &all)?;
        Ok(Self {
            computer,
            home,
            transcripts,
            record,
        })
    }

    pub fn claude_session(&self, id: &str, words: &str) -> NewSession {
        NewSession {
            agent: AgentKind::ClaudeCode,
            model: None,
            ..self.computer.session(id, words)
        }
    }

    /// What the program has recorded about this.
    pub fn recorded(&self, event: &str) -> Vec<Value> {
        let text = fs::read_to_string(&self.record).unwrap_or_default();
        text.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|entry| entry["event"] == event)
            .collect()
    }

    pub fn starts(&self) -> Vec<Value> {
        self.recorded("start")
    }

    fn trust(&self) -> TestResult<Value> {
        let text = fs::read_to_string(self.home.join(".claude.json"))?;
        Ok(serde_json::from_str(&text)?)
    }
}

/// The arguments that Claude Code was started with.
fn argv_of(start: &Value) -> TestResult<Vec<&str>> {
    Ok(start["argv"]
        .as_array()
        .ok_or("no arguments")?
        .iter()
        .filter_map(Value::as_str)
        .collect())
}

/// Starts a session and waits until its first turn is over, returning the conversation that
/// Claude Code named and the events of the turn.
async fn first_turn(host: &Host, new: &NewSession) -> TestResult<(String, Vec<Event>)> {
    host.start(new.clone()).await?;
    let events = events_until(host, &new.id, SessionState::Finished, true).await?;
    let conversation = match &events[1] {
        Event::Ready { session } if !session.is_empty() => session.clone(),
        other => return Err(format!("no session was ready: {other:?}").into()),
    };
    Ok((conversation, events))
}

/// The person's yes to the folder counts for Claude Code, and Claude Code got no entry point of
/// EvoMix's own.
fn assert_trusted_and_started(fake: &Fake, conversation: &str) -> TestResult {
    let project = fake.computer.project().canonicalize()?;
    let name = project.to_str().ok_or("the project has no name")?;
    let trusted = fake.trust()?;
    assert_eq!(
        trusted["projects"][name]["hasTrustDialogAccepted"],
        Value::Bool(true),
        "{trusted}"
    );
    let starts = fake.starts();
    assert_eq!(starts.len(), 1, "{starts:?}");
    assert_eq!(starts[0]["cwd"].as_str(), Some(name));
    let argv = argv_of(&starts[0])?;
    assert!(
        argv.windows(2)
            .any(|pair| pair == ["--session-id", conversation]),
        "the conversation has the identifier that Claude Code named: {argv:?}"
    );
    assert!(argv.contains(&"--settings"), "{argv:?}");
    assert_eq!(
        starts[0]["env"]["CLAUDE_CODE_ENTRYPOINT"],
        Value::Bool(false),
        "EvoMix leaves the entry point of Claude Code alone"
    );
    Ok(())
}

#[tokio::test]
async fn claude_code_starts_with_the_persons_yes_and_answers_messages() -> TestResult {
    let fake = Fake::new(&[])?;
    let host = fake.computer.trusting_host().await?;
    let new = fake.claude_session("s", "say hi");

    let (conversation, events) = first_turn(&host, &new).await?;
    let expected = [
        said("say hi"),
        Event::Ready {
            session: conversation.clone(),
        },
        taken(1),
        text("Hello "),
        text("from the fake."),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_trusted_and_started(&fake, &conversation)?;

    say(&host, &new.id, "think").await?;
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(
        &events[6..],
        [
            said("think"),
            taken(7),
            text("The answer is 42."),
            Event::Waiting
        ]
    );
    assert_eq!(fake.starts().len(), 1, "the same Claude Code answers both");
    host.close().await;
    Ok(())
}

#[tokio::test]
async fn claude_code_that_was_stopped_goes_on_with_the_same_conversation() -> TestResult {
    let fake = Fake::new(&[])?;
    let host = fake.computer.trusting_host().await?;
    let new = fake.claude_session("s", "say hi");
    let (conversation, _) = first_turn(&host, &new).await?;
    say(&host, &new.id, "think").await?;
    events_until(&host, &new.id, SessionState::Finished, true).await?;
    let transcript = fake.transcripts.join(format!("{conversation}.jsonl"));
    assert!(transcript.is_file(), "{}", transcript.display());

    host.stop(&new.id).await;
    say(&host, &new.id, "say hi").await?;
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(
        &events[10..],
        [
            Event::Stopped,
            said("say hi"),
            Event::Ready {
                session: conversation.clone(),
            },
            taken(12),
            text("Hello "),
            text("from the fake."),
            Event::Waiting
        ]
    );
    let starts = fake.starts();
    assert_eq!(starts.len(), 2, "the second Claude Code resumes it");
    let arguments = argv_of(&starts[1])?;
    assert!(arguments.contains(&"--resume"), "{arguments:?}");
    assert!(
        !arguments.contains(&"--permission-mode"),
        "the settings of the person decide: {arguments:?}"
    );
    host.close().await;
    Ok(())
}

#[tokio::test]
async fn claude_code_that_is_too_old_is_in_the_conversation() -> TestResult {
    let fake = Fake::new(&[("FAKE_CLAUDE_VERSION", "2.1.300 (Claude Code)")])?;
    let host = fake.computer.trusting_host().await?;
    let new = fake.claude_session("s", "say hi");

    host.start(new.clone()).await?;

    let events = events_until(&host, &new.id, SessionState::Failed, false).await?;
    let reason = "Claude Code 2.1.300 is too old.\n\
        Install Claude Code 2.1.335 or later. Then send the message again.";
    assert_eq!(
        events,
        [
            said("say hi"),
            Event::Failed(reason.to_owned()),
            Event::Waiting
        ]
    );
    assert!(
        fake.starts().is_empty(),
        "it never runs: {:?}",
        fake.starts()
    );
    host.close().await;
    Ok(())
}
