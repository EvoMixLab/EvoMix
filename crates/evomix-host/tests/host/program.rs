use std::fs;

use evomix_host::{Environment, Program, ProgramError};

use crate::scripted::Scripted;
use crate::{TestResult, programs};

/// An environment in which the scripted agent prints this instead of its version.
fn environment(version: &str) -> Environment {
    let path = format!("/usr/bin:/bin:{}", programs().display());
    [("PATH", path.as_str()), ("VERSION", version)]
        .into_iter()
        .collect()
}

async fn find(environment: Environment) -> Result<Program, ProgramError> {
    Program::find::<Scripted>(environment).await
}

#[tokio::test]
async fn an_installed_agent_is_found_with_its_version() -> TestResult {
    for text in ["1.10.0 (Scripted Agent)", "scripted-agent 1.10.0"] {
        let program = find(environment(text)).await?;

        assert_eq!(program.path, programs().join("scripted-agent"));
        assert_eq!(program.version.to_string(), "1.10.0");
    }
    Ok(())
}

#[tokio::test]
async fn an_agent_that_is_not_installed_is_reported() {
    let environment = [("PATH", "/usr/bin:/bin")].into_iter().collect();

    let error = find(environment).await.err();
    assert_eq!(
        error.map(|error| error.to_string()).as_deref(),
        Some("scripted-agent is not in the PATH")
    );
}

#[tokio::test]
async fn a_file_that_is_not_a_program_is_passed_over() -> TestResult {
    let folder = tempfile::tempdir()?;
    fs::write(folder.path().join("scripted-agent"), "")?;
    let path = format!("{}:{}", folder.path().display(), programs().display());
    let environment = [("PATH", path.as_str()), ("VERSION", "2.0.0")]
        .into_iter()
        .collect();

    assert_eq!(
        find(environment).await?.path,
        programs().join("scripted-agent")
    );
    Ok(())
}

#[tokio::test]
async fn a_relative_folder_in_the_path_is_passed_over() {
    let environment = [("PATH", "tests/host/programs"), ("VERSION", "2.0.0")]
        .into_iter()
        .collect();

    let found = find(environment).await;
    assert!(
        matches!(found, Err(ProgramError::Missing { .. })),
        "{found:?}"
    );
}

#[tokio::test]
async fn an_agent_that_is_too_old_is_reported_with_both_versions() {
    let Err(ProgramError::TooOld { found, lowest, .. }) = find(environment("1.9.9")).await else {
        panic!("1.9.9 is older than 1.10.0");
    };

    assert_eq!(
        [found, lowest].map(|version| version.to_string()),
        ["1.9.9", "1.10.0"]
    );
}

/// Why the scripted agent has no version.
async fn reason(version: &str) -> Option<String> {
    match find(environment(version)).await {
        Err(ProgramError::NoVersion { reason, .. }) => Some(reason.to_string()),
        _ => None,
    }
}

#[tokio::test]
async fn an_agent_without_a_version_is_reported() {
    assert_eq!(
        reason("no idea").await.as_deref(),
        Some("it printed \"no idea\"")
    );
    assert_eq!(
        reason("").await.as_deref(),
        Some("exit status: 1\nthe installation is damaged")
    );
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_hangs_is_reported() {
    assert_eq!(
        reason("hang").await.as_deref(),
        Some("no answer within 10 seconds")
    );
}

#[tokio::test]
async fn much_output_instead_of_a_version_is_quoted_briefly() {
    let printed = "no number here ".repeat(1000);

    let error = find(environment(&printed)).await.err();
    let message = error.map(|error| error.to_string()).unwrap_or_default();
    assert!(message.contains("it printed \"no number here"), "{message}");
    assert!(message.len() < 600, "{} characters", message.len());
}
