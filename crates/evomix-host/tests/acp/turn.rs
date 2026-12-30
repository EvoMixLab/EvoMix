use agent_client_protocol::v1::schema::{
    ContentBlock, PermissionOptionKind, StopReason, ToolCallStatus,
};
use evomix_host::acp::driver::DriverErrorKind;
use evomix_host::acp::hook_types::{HookEvent, InterruptHook, StopFailureHook, StopHook};
use evomix_host::acp::turn::format_prompt_text;
use evomix_host::acp::turn::{TurnEndSignal, map_turn_end};
use serde_json::json;

use crate::TestResult;

#[test]
fn wire_enums_match_acp_v1_exact_strings() -> TestResult {
    assert_eq!(
        serde_json::to_value(StopReason::EndTurn)?,
        json!("end_turn")
    );
    assert_eq!(
        serde_json::to_value(StopReason::MaxTokens)?,
        json!("max_tokens")
    );
    assert_eq!(
        serde_json::to_value(StopReason::MaxTurnRequests)?,
        json!("max_turn_requests")
    );
    assert_eq!(serde_json::to_value(StopReason::Refusal)?, json!("refusal"));
    assert_eq!(
        serde_json::to_value(StopReason::Cancelled)?,
        json!("cancelled")
    );

    assert_eq!(
        serde_json::to_value(PermissionOptionKind::AllowOnce)?,
        json!("allow_once")
    );
    assert_eq!(
        serde_json::to_value(PermissionOptionKind::AllowAlways)?,
        json!("allow_always")
    );
    assert_eq!(
        serde_json::to_value(PermissionOptionKind::RejectOnce)?,
        json!("reject_once")
    );
    assert_eq!(
        serde_json::to_value(PermissionOptionKind::RejectAlways)?,
        json!("reject_always")
    );

    assert_eq!(
        serde_json::to_value(ToolCallStatus::Pending)?,
        json!("pending")
    );
    assert_eq!(
        serde_json::to_value(ToolCallStatus::InProgress)?,
        json!("in_progress")
    );
    assert_eq!(
        serde_json::to_value(ToolCallStatus::Completed)?,
        json!("completed")
    );
    assert_eq!(
        serde_json::to_value(ToolCallStatus::Failed)?,
        json!("failed")
    );
    Ok(())
}

#[test]
fn stop_and_max_tokens_and_interrupt_matrix() -> TestResult {
    let stop = TurnEndSignal::Stop {
        last_assistant_message: Some("done".into()),
    };
    assert_eq!(map_turn_end(&stop, false)?.stop_reason, StopReason::EndTurn);
    assert_eq!(
        map_turn_end(&stop, true)?.stop_reason,
        StopReason::Cancelled
    );

    let max_tokens = TurnEndSignal::StopFailure {
        error: "max_output_tokens".into(),
        error_details: None,
        last_assistant_message: Some("partial".into()),
    };
    assert_eq!(
        map_turn_end(&max_tokens, false)?.stop_reason,
        StopReason::MaxTokens
    );
    assert_eq!(
        map_turn_end(&max_tokens, true)?.stop_reason,
        StopReason::Cancelled
    );

    let user_stop = TurnEndSignal::Interrupt {
        source: "user".into(),
        reason: "stop".into(),
        via: Some("terminal".into()),
    };
    assert_eq!(
        map_turn_end(&user_stop, false)?.stop_reason,
        StopReason::Cancelled
    );

    let refused = TurnEndSignal::Interrupt {
        source: "system".into(),
        reason: "permission_denied".into(),
        via: None,
    };
    assert_eq!(
        map_turn_end(&refused, false)?.stop_reason,
        StopReason::Refusal
    );
    assert_eq!(
        map_turn_end(&refused, true)?.stop_reason,
        StopReason::Cancelled
    );

    let rewind = TurnEndSignal::Interrupt {
        source: "user".into(),
        reason: "rewind".into(),
        via: Some("terminal".into()),
    };
    let outcome = map_turn_end(&rewind, false)?;
    assert_eq!(outcome.stop_reason, StopReason::Cancelled);
    let meta = outcome.meta.ok_or("rewind meta expected")?;
    assert_eq!(meta.get("evomix/interrupted"), Some(&json!("rewind")));
    assert_eq!(
        map_turn_end(&rewind, true)?.stop_reason,
        StopReason::Cancelled
    );
    Ok(())
}

#[test]
fn only_a_system_permission_denial_is_a_refusal() -> TestResult {
    // A user's Esc while a question is open reports the same reason, so it must not refuse.
    let user_esc = TurnEndSignal::Interrupt {
        source: "user".into(),
        reason: "permission_denied".into(),
        via: Some("terminal".into()),
    };
    assert_eq!(
        map_turn_end(&user_esc, false)?.stop_reason,
        StopReason::Cancelled
    );
    Ok(())
}

#[test]
fn stop_failure_error_mapping_uses_allowed_codes_and_kind_data() {
    let rate = TurnEndSignal::StopFailure {
        error: "rate_limit".into(),
        error_details: Some("429".into()),
        last_assistant_message: Some("API Error: Rate limit reached".into()),
    };
    let error = map_turn_end(&rate, false)
        .err()
        .unwrap_or_else(unreachable_err);
    assert_eq!(error.kind, DriverErrorKind::RateLimit);
    assert_eq!(error.hook_kind.as_deref(), Some("rate_limit"));
    assert_eq!(error.detail, "429");

    let auth = TurnEndSignal::StopFailure {
        error: "authentication_failed".into(),
        error_details: Some("401".into()),
        last_assistant_message: None,
    };
    let auth_err = map_turn_end(&auth, false)
        .err()
        .unwrap_or_else(unreachable_err);
    assert_eq!(auth_err.kind, DriverErrorKind::Authentication);
    assert_eq!(auth_err.detail, "401");

    for kind in [
        "oauth_org_not_allowed",
        "account_on_hold",
        "billing_error",
        "invalid_request",
        "model_not_found",
        "server_error",
        "cloud_credential_error",
        "unknown",
    ] {
        let signal = TurnEndSignal::StopFailure {
            error: kind.to_owned(),
            error_details: Some("details".into()),
            last_assistant_message: Some(String::new()),
        };
        let error = match map_turn_end(&signal, false) {
            Ok(_) => panic!("{kind} must not succeed"),
            Err(error) => error,
        };
        assert_eq!(error.kind, DriverErrorKind::General, "{kind}");
        assert_eq!(error.hook_kind.as_deref(), Some(kind), "{kind}");
    }
}

#[test]
fn stop_failure_detail_prefers_error_details_when_both_present() {
    let signal = TurnEndSignal::StopFailure {
        error: "rate_limit".into(),
        error_details: Some("429".into()),
        last_assistant_message: Some("API Error: Rate limit reached".into()),
    };
    let error = map_turn_end(&signal, false)
        .err()
        .unwrap_or_else(unreachable_err);
    assert_eq!(error.detail, "429");
}

#[test]
fn stop_failure_detail_falls_back_to_last_message_when_details_are_empty() {
    let signal = TurnEndSignal::StopFailure {
        error: "rate_limit".into(),
        error_details: Some(String::new()),
        last_assistant_message: Some("API Error: Rate limit reached".into()),
    };
    let error = map_turn_end(&signal, false)
        .err()
        .unwrap_or_else(unreachable_err);
    assert_eq!(error.detail, "API Error: Rate limit reached");
}

#[test]
fn stop_failure_detail_stays_empty_when_no_text_is_present() {
    let signal = TurnEndSignal::StopFailure {
        error: "server_error".into(),
        error_details: None,
        last_assistant_message: None,
    };
    let error = map_turn_end(&signal, false)
        .err()
        .unwrap_or_else(unreachable_err);
    assert_eq!(error.hook_kind.as_deref(), Some("server_error"));
    assert_eq!(error.detail, "");
}

fn unreachable_err() -> evomix_host::acp::driver::DriverError {
    evomix_host::acp::driver::DriverError::general("expected error")
}

#[test]
fn turn_end_signal_extracts_from_typed_hook_events() {
    let stop = HookEvent::Stop(StopHook {
        last_assistant_message: Some("hi".into()),
        ..Default::default()
    });
    assert_eq!(
        TurnEndSignal::from_hook(&stop),
        Some(TurnEndSignal::Stop {
            last_assistant_message: Some("hi".into())
        })
    );

    let interrupt = HookEvent::Interrupt(InterruptHook {
        source: "system".into(),
        reason: "permission_denied".into(),
        via: Some("api".into()),
        ..Default::default()
    });
    assert!(matches!(
        TurnEndSignal::from_hook(&interrupt),
        Some(TurnEndSignal::Interrupt { .. })
    ));

    let failure = HookEvent::StopFailure(StopFailureHook {
        error: "rate_limit".into(),
        ..Default::default()
    });
    assert!(matches!(
        TurnEndSignal::from_hook(&failure),
        Some(TurnEndSignal::StopFailure { .. })
    ));
}

#[test]
fn prompt_text_joins_text_blocks_and_formats_resource_links() -> TestResult {
    let blocks = vec![
        ContentBlock::Text(agent_client_protocol::v1::schema::TextContent::new(
            "first line",
        )),
        ContentBlock::Text(agent_client_protocol::v1::schema::TextContent::new(
            "second",
        )),
    ];
    assert_eq!(format_prompt_text(&blocks), "first line\nsecond");

    let link = ResourceLink::new("notes.md", "file:///tmp/notes.md");
    let mixed = vec![
        ContentBlock::Text(agent_client_protocol::v1::schema::TextContent::new(
            "read this",
        )),
        ContentBlock::ResourceLink(link),
    ];
    assert_eq!(format_prompt_text(&mixed), "read this\n/tmp/notes.md");
    assert!(
        !format_prompt_text(&mixed).contains('@'),
        "resource_link must not use @path (triggers Read expansion)"
    );
    Ok(())
}

use agent_client_protocol::v1::schema::ResourceLink;
