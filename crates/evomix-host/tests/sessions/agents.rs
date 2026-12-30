//! Which agents a person can choose.

use std::path::Path;

use evomix_host::{AgentKind, AgentReport, AgentStatus, Host, Version};

use crate::TestResult;
use crate::stand_in::programs;
use crate::support::Computer;

async fn codex(host: &Host) -> TestResult<AgentStatus> {
    let reports = host.agents().await?;
    let [
        AgentReport {
            agent,
            needed,
            status,
        },
    ] = <[_; 1]>::try_from(reports).map_err(|reports| format!("{reports:?}"))?;
    assert_eq!((agent, needed), (AgentKind::Codex, Version::new(0, 160, 0)));
    Ok(status)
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
