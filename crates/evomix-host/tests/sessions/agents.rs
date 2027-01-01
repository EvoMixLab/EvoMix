//! Which agents a person can choose.

use std::path::Path;

use evomix_host::{AgentKind, AgentStatus, Host, Version};

use crate::TestResult;
use crate::stand_in::programs;
use crate::support::Computer;

/// The status of one agent in the menu, which holds Codex and Claude Code, each once.
async fn status(host: &Host, wanted: AgentKind) -> TestResult<AgentStatus> {
    let mut reports = host.agents().await?;
    let codex = reports
        .iter()
        .position(|report| report.agent == AgentKind::Codex)
        .ok_or("the menu does not hold Codex")?;
    let codex = reports.remove(codex);
    assert_eq!(
        (codex.agent, codex.needed),
        (AgentKind::Codex, Version::new(0, 160, 0))
    );
    let claude_code = reports
        .iter()
        .position(|report| report.agent == AgentKind::ClaudeCode)
        .ok_or("the menu does not hold Claude Code")?;
    let claude_code = reports.remove(claude_code);
    assert_eq!(
        (claude_code.agent, claude_code.needed),
        (AgentKind::ClaudeCode, Version::new(2, 1, 335))
    );
    assert!(reports.is_empty(), "the menu holds more: {reports:?}");
    let status = match wanted {
        AgentKind::Codex => codex.status,
        AgentKind::ClaudeCode => claude_code.status,
    };
    Ok(status)
}

async fn codex(host: &Host) -> TestResult<AgentStatus> {
    status(host, AgentKind::Codex).await
}

#[tokio::test]
async fn the_menu_knows_what_is_installed() -> TestResult {
    let path = programs().join("codex");
    let ready = |version: &str| -> TestResult<AgentStatus> {
        let version = Version::parse(version)?;
        Ok(AgentStatus::Ready {
            version,
            path: path.clone(),
        })
    };
    for (variables, expected) in [
        (&[][..], ready("0.160.0+stand-in")?),
        (&[("STAND_IN_VERSION", "0.180.1")], ready("0.180.1")?),
        (
            &[("STAND_IN_VERSION", "0.150.0")],
            AgentStatus::TooOld {
                version: Version::new(0, 150, 0),
                path: path.clone(),
            },
        ),
        (
            &[("STAND_IN_VERSION", "broken")],
            AgentStatus::NoVersion {
                path: path.clone(),
                reason: "it printed \"codex-cli broken\"".to_owned(),
            },
        ),
    ] {
        let computer = Computer::new(variables)?;
        assert_eq!(codex(&computer.host().await?).await?, expected);
    }
    Ok(())
}

#[tokio::test]
async fn the_shell_is_read_again_each_time() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;
    for _ in 0..2 {
        computer.change_shell(&computer.data(), &[])?;
        assert_eq!(codex(&host).await?, AgentStatus::Missing);

        computer.change_shell(&programs(), &[])?;
        assert!(matches!(codex(&host).await?, AgentStatus::Ready { .. }));
    }
    Ok(())
}

#[tokio::test]
async fn a_shell_that_fails_is_an_error() -> TestResult {
    let computer = Computer::new(&[])?;
    for (shell, reason) in [
        ("/no/such/shell", "No such file or directory (os error 2)"),
        ("/usr/bin/false", "exit status: 1\n"),
    ] {
        let host = computer.host_with(Path::new(shell)).await?;
        let Err(error) = host.agents().await else {
            return Err(format!("{shell} is no shell").into());
        };
        assert_eq!(error.shell, Path::new(shell));
        assert_eq!(error.reason.to_string(), reason);
        host.close().await;
    }
    Ok(())
}

#[tokio::test]
async fn claude_code_is_in_the_menu_and_missing_without_its_program() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.host().await?;

    assert_eq!(
        status(&host, AgentKind::ClaudeCode).await?,
        AgentStatus::Missing
    );
    Ok(())
}
