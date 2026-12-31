//! Which hook decision each reply of the client turns into.

use evomix_host::acp::permissions::{
    CANCELLED_MESSAGE, INVALID_OPTION_MESSAGE, INVALID_OUTCOME_MESSAGE,
};
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock_driver::MockDriver;
use crate::permission_hook::{PostedHook, denied};
use crate::wire_frames::offered_option_ids;
use crate::wire_session::WireSession;

fn assert_known_option_kinds(permission: &Value) -> TestResult {
    let options = permission["params"]["options"]
        .as_array()
        .ok_or("options array")?;
    for option in options {
        let kind = option["kind"].as_str().unwrap_or_default();
        assert!(
            matches!(
                kind,
                "allow_once" | "allow_always" | "reject_once" | "reject_always"
            ),
            "valid PermissionOptionKind {kind}"
        );
    }
    Ok(())
}

async fn assert_allow_session_passes_rule_on(session: &WireSession) -> TestResult {
    let input = json!({"command": "python3 -c \"print(1)\""});
    let suggestions = json!([{
        "type": "addRules",
        "rules": [{"toolName": "Bash", "ruleContent": "python3 -c \"print(1)\""}],
        "behavior": "allow",
        "destination": "localSettings"
    }]);
    let hook = session.post_permission("Bash", input.clone(), suggestions)?;
    let permission = session.client.next_permission_request().await?;
    assert_eq!(
        offered_option_ids(&permission)?,
        vec![
            "allow-once",
            "allow-session",
            "reject-once",
            "reject-with-reason",
            "reject-and-stop"
        ]
    );
    assert_known_option_kinds(&permission)?;
    session.select_option(&permission, "allow-session").await?;

    let decision = hook.decision().await?;
    assert_eq!(decision["behavior"], json!("allow"));
    assert_eq!(decision["updatedInput"], input);
    let rule_update = &decision["updatedPermissions"][0];
    assert_eq!(rule_update["destination"], json!("session"));
    assert_eq!(
        rule_update["rules"][0]["ruleContent"],
        json!("python3 -c \"print(1)\"")
    );
    Ok(())
}

async fn assert_plan_can_be_allowed_once(session: &WireSession) -> TestResult {
    let plan = json!({"plan": "## Plan\nDo things"});
    let hook = session.post_permission("ExitPlanMode", plan.clone(), json!([]))?;
    let permission = session.client.next_permission_request().await?;
    assert!(
        permission["params"]["toolCall"]["content"].is_array(),
        "plan content present on toolCall for ExitPlanMode"
    );
    session.select_option(&permission, "allow-once").await?;
    assert_eq!(
        hook.decision().await?,
        json!({"behavior": "allow", "updatedInput": plan})
    );
    Ok(())
}

#[tokio::test]
async fn allow_once_and_allow_session_exact_hook_replies_over_wire() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    assert_allow_session_passes_rule_on(&session).await?;
    assert_plan_can_be_allowed_once(&session).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}

/// Asks for a permission without suggested rules, and returns the hook and the client's request.
async fn ask_for_ls(session: &WireSession) -> TestResult<(PostedHook, Value)> {
    let hook = session.post_permission("Bash", json!({"command": "ls -la"}), json!([]))?;
    let permission = session.client.next_permission_request().await?;
    Ok((hook, permission))
}

async fn assert_bad_results_deny(session: &WireSession) -> TestResult {
    let selected =
        |option_id: &str| json!({"outcome": {"outcome": "selected", "optionId": option_id}});
    let bad_results = [
        (Value::Null, INVALID_OUTCOME_MESSAGE),
        (json!(123), INVALID_OUTCOME_MESSAGE),
        (json!({"outcome": "selected"}), INVALID_OUTCOME_MESSAGE),
        (
            json!({"outcome": {"outcome": "selected"}}),
            INVALID_OUTCOME_MESSAGE,
        ),
        (
            json!({"outcome": {"outcome": "unknown-tag"}}),
            INVALID_OUTCOME_MESSAGE,
        ),
        (selected("bogus-id"), INVALID_OPTION_MESSAGE),
        // Without a suggested rule the request does not offer allow-session.
        (selected("allow-session"), INVALID_OPTION_MESSAGE),
        (
            json!({"outcome": {"outcome": "cancelled"}}),
            CANCELLED_MESSAGE,
        ),
    ];
    for (result, want_message) in bad_results {
        let (hook, permission) = ask_for_ls(session).await?;
        session
            .client
            .respond(permission["id"].clone(), result.clone())
            .await?;
        assert_eq!(
            hook.decision().await?,
            denied(want_message),
            "result {result}"
        );
        // Late second answer for same request id must be ignored and never send another response.
        session.select_option(&permission, "allow-once").await?;
    }
    Ok(())
}

async fn assert_client_errors_deny(session: &WireSession) -> TestResult {
    for (code, want_message) in [
        (-32800, CANCELLED_MESSAGE),
        (-32603, INVALID_OUTCOME_MESSAGE),
        (-32000, INVALID_OUTCOME_MESSAGE),
    ] {
        let (hook, permission) = ask_for_ls(session).await?;
        session
            .client
            .respond_error(permission["id"].clone(), code, "client error")
            .await?;
        assert_eq!(hook.decision().await?, denied(want_message), "error {code}");
    }
    Ok(())
}

#[tokio::test]
async fn malformed_results_and_client_errors_never_allow_permission() -> TestResult {
    let session = WireSession::start(MockDriver::new()).await?;
    assert_bad_results_deny(&session).await?;
    assert_client_errors_deny(&session).await?;
    session.client.shutdown_and_join().await??;
    Ok(())
}
