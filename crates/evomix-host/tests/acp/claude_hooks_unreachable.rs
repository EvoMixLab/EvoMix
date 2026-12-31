//! Settings that keep Claude Code's hooks from EvoMix: the driver says so and ends the process.

use std::time::Duration;

use crate::TestResult;
use crate::claude_fake::{
    FakeClaude, call, config, error_kind, error_message, is_running, new_session,
};
use crate::wire_frames::error_code;
use crate::wire_harness::WireClient;

#[tokio::test]
async fn a_start_that_reports_idle_without_session_start_names_the_settings_that_block_hooks()
-> TestResult {
    let fake = FakeClaude::new()?;
    let driver = fake.driver_waiting(
        &[("FAKE_CLAUDE_MODE", "idle-no-session-start")],
        Duration::from_secs(1),
    );
    let client = WireClient::start_with(driver, config());
    client.initialize().await?;

    let reply = call(&client, "session/new", new_session(fake.cwd()?)).await?;
    assert_eq!(error_code(&reply), Some(-31000), "{reply}");
    assert_eq!(error_kind(&reply), Some("hooks_unreachable"), "{reply}");
    let message = error_message(&reply);
    assert!(
        message.contains("no SessionStart hook for this session reached EvoMix"),
        "{reply}"
    );
    assert!(message.contains("disableAllHooks"), "{reply}");
    assert!(message.contains("allowManagedHooksOnly"), "{reply}");
    assert!(
        !message.contains("trust"),
        "no screen that waits for a person is named: {reply}"
    );
    assert_eq!(
        fake.events("ready").len(),
        1,
        "the terminal reported state=idle, so the missing SessionStart is the hooks"
    );
    let pid = fake.pid()?;
    assert!(
        !is_running(pid).await?,
        "claude is gone before the failed start answers"
    );
    client.shutdown_and_join().await??;
    Ok(())
}
