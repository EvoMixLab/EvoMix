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
    assert!(
        config.close_deadline >= Duration::from_secs(8),
        "close deadline must cover a driver's graceful shutdown: {:?}",
        config.close_deadline
    );
    assert!(
        config.session_ready_timeout > Duration::from_secs(10),
        "readiness backstop must not fire before the driver's 10 s readiness error: {:?}",
        config.session_ready_timeout
    );
}
