//! The command that Claude Code runs when a session starts: it hands the event to EvoMix, whatever the person has
//! set for `curl`, and shows the session's token to nobody.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;

use evomix_host::acp::{HookEvent, HookReceiver};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::process::Command;

use crate::TestResult;
use crate::receiver_setup::{LONG_EXPIRY, ReceiverSetup};

fn bridge_command(receiver: &HookReceiver) -> TestResult<String> {
    let settings = std::fs::read_to_string(receiver.settings_path())?;
    let settings: Value = serde_json::from_str(&settings)?;
    settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "no SessionStart command".into())
}

/// Runs the command as Claude Code does: in a shell, with the event on its standard input.
async fn run_behind_a_proxy(
    command: &str,
    home: &Path,
    proxy: &str,
    event: &Value,
) -> TestResult<Output> {
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(command).env("HOME", home);
    for name in ["http_proxy", "all_proxy", "ALL_PROXY"] {
        shell.env(name, proxy);
    }
    for name in ["no_proxy", "NO_PROXY", "CURL_HOME", "XDG_CONFIG_HOME"] {
        shell.env_remove(name);
    }
    let mut child = shell
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or("the command has no input")?;
    stdin.write_all(event.to_string().as_bytes()).await?;
    drop(stdin);
    let output = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output());
    Ok(output.await??)
}

#[tokio::test]
async fn the_start_of_a_session_arrives_past_a_proxy_and_the_persons_curl_options() -> TestResult {
    let mut setup = ReceiverSetup::start("s-bridge", LONG_EXPIRY).await?;
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let proxy_url = format!("http://{}", proxy.local_addr()?);
    let home = tempfile::tempdir()?;
    // `include` would put the head of the answer in front of the JSON that Claude Code reads.
    let person = format!("include\nproxy = \"{proxy_url}\"\n");
    std::fs::write(home.path().join(".curlrc"), person)?;

    let event = json!({
        "session_id": "s-bridge", "hook_event_name": "SessionStart", "source": "startup",
    });
    let command = bridge_command(&setup.receiver)?;
    let output = run_behind_a_proxy(&command, home.path(), &proxy_url, &event).await?;

    let asked_proxy = tokio::time::timeout(Duration::from_millis(50), proxy.accept()).await;
    assert!(asked_proxy.is_err(), "the token never goes to a proxy");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "{}", "{output:?}");
    assert!(matches!(
        setup.events.try_recv(),
        Ok(HookEvent::SessionStart(hook)) if hook.source.as_deref() == Some("startup")
    ));
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn the_command_keeps_the_token_in_a_private_file() -> TestResult {
    let setup = ReceiverSetup::start("s-bridge-token", LONG_EXPIRY).await?;
    let command = bridge_command(&setup.receiver)?;
    let url = setup.receiver.hook_url("SessionStart");
    let token = url.rsplit('/').nth(1).ok_or("no token in the hook URL")?;
    assert!(
        !command.contains(token) && !command.contains("http://"),
        "everybody on the computer can read the arguments of a program: {command}"
    );

    let options = setup
        .receiver
        .settings_path()
        .with_file_name("session-start.curl");
    assert!(command.contains(&options.display().to_string()));
    assert!(std::fs::read_to_string(&options)?.contains(&format!("url = \"{url}\"")));
    let mode = std::fs::metadata(&options)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    setup.receiver.close();
    assert!(!options.exists(), "the file goes away with the session");
    Ok(())
}
