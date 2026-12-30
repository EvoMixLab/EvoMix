//! Default timings of the ACP server must outlast the deadlines that the driver enforces itself.

use std::time::Duration;

use evomix_host::acp::AcpServerConfig;

#[test]
fn default_timings_outlast_the_driver_deadlines() {
    let config = AcpServerConfig::default();
    assert!(
        config.cancel_fallback >= Duration::from_secs(5),
        "cancel fallback must outlast the driver's 3 s cancel deadline with margin: {:?}",
        config.cancel_fallback
    );
    assert_eq!(
        config.close_deadline,
        Duration::from_secs(15),
        "the driver waits 10 s for its supervisor before it answers, so the server waits longer"
    );
    assert_eq!(
        config.session_ready_timeout,
        Duration::from_secs(60),
        "the start backstop outlasts the driver's three 10 s limits: claude --version, supervisor start and readiness"
    );
}
