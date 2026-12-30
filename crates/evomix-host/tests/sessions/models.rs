//! Which models an agent offers.

use std::process::Command;
use std::time::Duration;

use evomix_host::{AgentKind, Host, Model, ModelsError};
use tokio::time::{pause, sleep};

use crate::TestResult;
use crate::stand_in::programs;
use crate::support::Computer;

async fn models(host: &Host) -> Result<Vec<Model>, ModelsError> {
    host.models(AgentKind::Codex).await
}

/// Why there is no list of models.
async fn reason(host: &Host) -> TestResult<String> {
    match models(host).await {
        Ok(models) => Err(format!("{models:?}").into()),
        Err(error) => Ok(error.reason),
    }
}

/// Fails if an app server that a test has started is still there.
fn assert_all_gone(computer: &Computer) -> TestResult {
    for (process, _) in computer.starts()? {
        let mut command = Command::new("ps");
        let found = command.args(["-p", &process.to_string()]).output()?;
        assert!(!found.status.success(), "{process} is still running");
    }
    Ok(())
}

#[tokio::test]
async fn all_pages_of_models_are_read() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;

    let models = models(&host).await?;

    let expected = [
        ("gpt-large", "Large"),
        ("gpt-small", "Small"),
        ("gpt-old", "Old One"),
    ];
    let model = |(id, name): (&str, &str)| Model {
        id: id.to_owned(),
        name: name.to_owned(),
    };
    assert_eq!(models, expected.map(model));
    assert_all_gone(&computer)
}

/// Nothing of a project runs there.
#[tokio::test]
async fn codex_is_asked_in_the_folder_of_the_database() -> TestResult {
    let computer = Computer::new(&[])?;

    models(&computer.host().await?).await?;

    let folders: Vec<_> = computer
        .starts()?
        .into_iter()
        .map(|start| start.1)
        .collect();
    assert_eq!(folders, [computer.data().canonicalize()?]);
    Ok(())
}

#[tokio::test]
async fn models_are_kept_until_agents_are_looked_for_again() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;

    let (first, second) = tokio::join!(models(&host), models(&host));
    assert_eq!(first?, second?);
    models(&host).await?;
    assert_eq!(computer.starts()?.len(), 1);

    host.agents().await?;
    models(&host).await?;
    assert_eq!(computer.starts()?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn an_agent_that_does_not_list_its_models_says_why() -> TestResult {
    let codex = programs().join("codex");
    let too_old = format!(
        "{} is version 0.150.0, and EvoMix needs 0.160.0 or later",
        codex.display()
    );
    for (variable, expected) in [
        (("STAND_IN_MODELS", "refuse"), "the list is not there"),
        (
            ("STAND_IN_MODELS", "babble"),
            "Codex wrote a line that is not a message: no JSON",
        ),
        (
            ("CODEX_HOME", ""),
            "exit status: 255\nCODEX_HOME is not set",
        ),
        (("STAND_IN_VERSION", "0.150.0"), &too_old),
    ] {
        let computer = Computer::new(&[variable])?;
        assert_eq!(reason(&computer.host().await?).await?, expected);
        assert_all_gone(&computer)?;
    }
    Ok(())
}

#[tokio::test]
async fn an_agent_that_says_nothing_is_given_up() -> TestResult {
    let computer = Computer::new(&[("STAND_IN_MODELS", "say nothing")])?;
    let host = computer.host().await?;
    let asked = host.clone();
    let asking = tokio::spawn(async move { models(&asked).await });
    while computer.starts()?.is_empty() {
        assert!(!asking.is_finished(), "nobody has asked Codex");
        sleep(Duration::from_millis(10)).await;
    }

    // From now on the time jumps ahead whenever nothing else happens.
    pause();

    let error = asking.await?.err().ok_or("it has listed them")?;
    assert_eq!(error.reason, "no answer within 10 seconds");
    assert_all_gone(&computer)
}

#[tokio::test]
async fn claude_code_offers_nothing_yet() -> TestResult {
    let computer = Computer::new(&[])?;

    let host = computer.host().await?;
    let error = host.models(AgentKind::ClaudeCode).await.err();

    let reason = error.map(|error| error.reason);
    assert_eq!(reason.as_deref(), Some("EvoMix cannot run Claude Code yet"));
    Ok(())
}

#[tokio::test]
async fn nothing_old_is_left_when_the_shell_cannot_be_read_any_more() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    models(&host).await?;
    std::fs::remove_file(computer.shell())?;

    let error = host.agents().await.err().ok_or("there is no shell")?;

    assert_eq!(reason(&host).await?, error.to_string());
    Ok(())
}

/// The next time that somebody opens the menu, it may work.
#[tokio::test]
async fn a_failure_is_not_kept() -> TestResult {
    let computer = Computer::new(&[])?;
    // The folder of the database has no programs yet.
    computer.change_shell(&computer.data(), &[])?;
    let host = computer.host().await?;
    assert_eq!(reason(&host).await?, "codex is not in the PATH");

    let installed = computer.data().join("codex");
    std::os::unix::fs::symlink(programs().join("codex"), installed)?;

    assert_eq!(models(&host).await?.len(), 3);
    Ok(())
}
