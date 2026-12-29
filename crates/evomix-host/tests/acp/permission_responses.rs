//! How the client's `session/request_permission` response is read, and that it counts only once.

use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::{RequestPermissionOutcome, RequestPermissionResponse};
use evomix_host::acp::permissions::{
    ALLOW_ONCE, CANCELLED_MESSAGE, DEFAULT_DENY_MESSAGE, INVALID_OPTION_MESSAGE, PermissionContext,
    PermissionTicket, REASON_META_KEY, TicketState, allow_decision, decision_for_option,
    decision_from_response, extract_refusal_reason, permission_hook_reply,
};
use serde_json::{Value, json};

use crate::TestResult;
use crate::permission_context::{context_for, selected_response};
use crate::permission_hook::denied;

#[test]
fn permission_response_wire_nesting_and_meta_placement_are_exact() -> TestResult {
    let context = context_for("Bash", json!({"command": "rm -rf x"}), vec![]);
    let outer_reason: RequestPermissionResponse = serde_json::from_value(json!({
        "outcome": {"outcome": "selected", "optionId": "reject-with-reason"},
        "_meta": {"evomix/reason": "Use ls -l"}
    }))?;
    let reason = extract_refusal_reason(outer_reason.meta.as_ref());
    assert_eq!(reason.as_deref(), Some("Use ls -l"));
    assert_eq!(
        decision_from_response(&outer_reason, &context),
        denied("Use ls -l")
    );

    let inner_reason: RequestPermissionResponse = serde_json::from_value(json!({
        "outcome": {"outcome": "selected", "optionId": "reject-with-reason", "_meta": {"evomix/reason": "inner only"}}
    }))?;
    assert_eq!(extract_refusal_reason(inner_reason.meta.as_ref()), None);
    for (response, message) in [
        (&inner_reason, DEFAULT_DENY_MESSAGE),
        (&outer_reason, "Use ls -l"),
    ] {
        assert_eq!(
            decision_from_response(response, &context)["message"],
            json!(message)
        );
    }

    let cancelled = RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled);
    assert_eq!(
        serde_json::to_value(&cancelled)?,
        json!({"outcome": {"outcome": "cancelled"}})
    );
    assert_eq!(
        decision_from_response(&cancelled, &context),
        denied(CANCELLED_MESSAGE)
    );
    assert_eq!(
        serde_json::to_value(selected_response(ALLOW_ONCE))?,
        json!({"outcome": {"outcome": "selected", "optionId": "allow-once"}})
    );
    Ok(())
}

fn assert_outer_reason_survives_round_trip(context: &PermissionContext) -> TestResult {
    let wire = r#"{"outcome":{"outcome":"selected","optionId":"reject-with-reason"},"_meta":{"evomix/reason":"not safe"}}"#;
    let parsed: RequestPermissionResponse = serde_json::from_str(wire)?;
    assert_eq!(
        parsed
            .meta
            .as_ref()
            .and_then(|meta| meta.get(REASON_META_KEY)),
        Some(&json!("not safe"))
    );
    assert_eq!(decision_from_response(&parsed, context), denied("not safe"));

    let serialized = serde_json::to_value(&parsed)?;
    assert_eq!(
        serialized,
        json!({
            "outcome": {"outcome": "selected", "optionId": "reject-with-reason"},
            "_meta": {"evomix/reason": "not safe"}
        })
    );
    assert!(serialized.get("optionId").is_none());
    assert!(
        serialized
            .pointer("/outcome/outcome")
            .is_some_and(Value::is_string)
    );
    Ok(())
}

#[test]
fn refusal_reason_comes_only_from_outer_meta() -> TestResult {
    let context = context_for("Bash", json!({"command": "rm -rf /tmp/x"}), vec![]);
    assert_outer_reason_survives_round_trip(&context)?;

    for (wire, message) in [
        (
            r#"{"outcome":{"outcome":"selected","optionId":"reject-with-reason","_meta":{"evomix/reason":"inner reason"}}}"#,
            DEFAULT_DENY_MESSAGE,
        ),
        (
            r#"{"outcome":{"outcome":"selected","optionId":"reject-with-reason","_meta":{"evomix/reason":"inner"}},"_meta":{"evomix/reason":"outer"}}"#,
            "outer",
        ),
        (
            r#"{"outcome":{"outcome":"selected","optionId":"reject-with-reason"},"_meta":{"evomix/reason":""}}"#,
            DEFAULT_DENY_MESSAGE,
        ),
        (r#"{"outcome":{"outcome":"cancelled"}}"#, CANCELLED_MESSAGE),
    ] {
        let response: RequestPermissionResponse = serde_json::from_str(wire)?;
        assert_eq!(
            decision_from_response(&response, &context),
            denied(message),
            "{wire}"
        );
    }
    Ok(())
}

#[test]
fn unknown_option_or_malformed_outcome_never_allows() -> TestResult {
    let context = context_for("Bash", json!({"command": "ls"}), vec![]);
    for unknown in ["allow-everything", "", "allow-session-for-real", "choice:0"] {
        let decision = decision_for_option(unknown, None, &context);
        assert_eq!(
            decision.get("behavior"),
            Some(&json!("deny")),
            "{unknown} must deny"
        );
        assert_eq!(
            decision.get("message"),
            Some(&json!(INVALID_OPTION_MESSAGE))
        );
    }

    let malformed: Result<RequestPermissionResponse, _> =
        serde_json::from_value(json!({"outcome": {"outcome": "surprise"}}));
    assert!(
        malformed.is_err(),
        "unknown outcome discriminator must fail schema parse"
    );

    let outcome = PermissionTicket::new()
        .settle_response(&Err(AcpError::invalid_params()), &context)
        .ok_or("pending ticket must settle")?;
    let body = outcome.http_body.unwrap_or_else(|| json!({}));
    assert_eq!(
        body.pointer("/hookSpecificOutput/decision/behavior"),
        Some(&json!("deny"))
    );
    Ok(())
}

type ClientAnswer = Result<RequestPermissionResponse, AcpError>;

fn assert_answered_ticket_stays_answered(
    answer: &ClientAnswer,
    context: &PermissionContext,
) -> TestResult {
    let mut ticket = PermissionTicket::new();
    assert_eq!(ticket.state(), TicketState::Pending);
    let outcome = ticket
        .settle_response(answer, context)
        .ok_or("first answer must produce outcome")?;
    assert_eq!(ticket.state(), TicketState::Answered);
    assert!(outcome.tool_allowed);
    assert!(!outcome.cancel_acp_request);
    assert_eq!(
        outcome.http_body,
        Some(permission_hook_reply(allow_decision(
            &context.tool_input,
            None
        )))
    );

    assert!(ticket.settle_response(answer, context).is_none());
    assert!(ticket.expire().is_none());
    assert!(ticket.cancel().is_none());
    assert!(ticket.http_closed().is_none());
    assert_eq!(ticket.state(), TicketState::Answered);
    Ok(())
}

fn assert_expired_ticket_denies_for_good(
    answer: &ClientAnswer,
    context: &PermissionContext,
) -> TestResult {
    let mut ticket = PermissionTicket::new();
    let outcome = ticket.expire().ok_or("expiry must settle pending ticket")?;
    assert_eq!(ticket.state(), TicketState::Expired);
    assert!(outcome.cancel_acp_request);
    assert!(!outcome.tool_allowed);
    assert_eq!(
        outcome
            .http_body
            .as_ref()
            .and_then(|body| body.pointer("/hookSpecificOutput/decision/behavior")),
        Some(&json!("deny"))
    );
    assert!(ticket.expire().is_none());
    assert!(ticket.settle_response(answer, context).is_none());
    Ok(())
}

#[test]
fn ticket_resolves_at_most_once_and_ignores_late_transitions() -> TestResult {
    let context = context_for("Bash", json!({"command": "ls"}), vec![]);
    let answer: ClientAnswer = Ok(selected_response(ALLOW_ONCE));
    assert_answered_ticket_stays_answered(&answer, &context)?;
    assert_expired_ticket_denies_for_good(&answer, &context)?;

    let mut cancelled = PermissionTicket::new();
    assert!(cancelled.cancel().is_some());
    assert_eq!(cancelled.state(), TicketState::Cancelled);
    assert!(cancelled.settle_response(&answer, &context).is_none());

    let mut closed = PermissionTicket::new();
    let outcome = closed.http_closed().ok_or("http_closed must settle")?;
    assert_eq!(closed.state(), TicketState::HttpClosed);
    assert!(outcome.http_body.is_none());
    assert!(outcome.cancel_acp_request);
    assert!(closed.settle_response(&answer, &context).is_none());
    Ok(())
}
