use std::path::Path;

use evomix_host::Environment;

use crate::{TestResult, programs};

/// Why the environment of this shell cannot be read.
async fn reason(shell: impl AsRef<Path>) -> Option<String> {
    let error = Environment::of_shell(shell.as_ref()).await.err()?;
    assert_eq!(error.shell, shell.as_ref());
    Some(error.reason.to_string())
}

#[tokio::test]
async fn a_shell_of_this_computer_knows_the_path() -> TestResult {
    let environment = Environment::of_shell(Path::new("/bin/bash")).await?;

    assert!(environment.get("PATH").is_some_and(|path| !path.is_empty()));
    Ok(())
}

#[tokio::test]
async fn what_the_shell_notes_for_itself_is_left_out() -> TestResult {
    let environment = Environment::of_shell(Path::new("/bin/bash")).await?;

    for name in ["PWD", "OLDPWD", "SHLVL", "_"] {
        assert_eq!(environment.get(name), None, "{name}");
    }
    Ok(())
}

#[tokio::test]
async fn a_profile_may_print_something_and_leave_a_program_running() -> TestResult {
    let environment = Environment::of_shell(&programs().join("talkative-shell")).await?;

    assert_eq!(environment.get("FROM_PROFILE"), Some("two\nlines".as_ref()));
    Ok(())
}

#[tokio::test]
async fn a_shell_that_fails_is_reported_with_its_errors() {
    assert_eq!(
        reason(programs().join("failing-shell")).await.as_deref(),
        Some("exit status: 3\nprofile: line 3: syntax error")
    );
}

#[tokio::test(start_paused = true)]
async fn a_shell_that_hangs_is_reported() {
    assert_eq!(
        reason(programs().join("hanging-shell")).await.as_deref(),
        Some("no answer within 10 seconds")
    );
}

#[tokio::test]
async fn a_shell_that_does_not_exist_is_reported() {
    assert_eq!(
        reason("/no/such/shell").await.as_deref(),
        Some("No such file or directory (os error 2)")
    );
}

#[tokio::test]
async fn a_program_that_is_not_a_shell_is_reported() {
    assert_eq!(
        reason("/usr/bin/true").await.as_deref(),
        Some("it printed no variables")
    );
}

#[test]
fn values_do_not_show_up_in_debug_output() {
    let environment: Environment = [("API_KEY", "secret")].into_iter().collect();

    assert_eq!(format!("{environment:?}"), r#"["API_KEY"]"#);
}
