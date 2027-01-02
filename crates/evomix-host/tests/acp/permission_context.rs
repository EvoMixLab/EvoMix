//! What a permission decision depends on: the tool call, the offered options and the client's answer.

use agent_client_protocol::v1::schema::{
    PermissionOption, RequestPermissionOutcome, RequestPermissionResponse,
    SelectedPermissionOutcome,
};
use evomix_host::acp::permissions::{PermissionContext, permission_options};
use serde_json::{Value, json};

pub(crate) fn context_for(
    tool_name: &str,
    tool_input: Value,
    suggestions: Vec<Value>,
) -> PermissionContext {
    let options = permission_options(tool_name, &tool_input, &suggestions);
    PermissionContext {
        cwd: None,
        reads: None,
        mcp_server: None,
        tool_name: tool_name.to_owned(),
        tool_input,
        suggestions,
        options,
    }
}

pub(crate) fn option_ids(options: &[PermissionOption]) -> Vec<&str> {
    options
        .iter()
        .map(|option| option.option_id.0.as_ref())
        .collect()
}

pub(crate) fn selected_response(option_id: &str) -> RequestPermissionResponse {
    RequestPermissionResponse::new(RequestPermissionOutcome::Selected(
        SelectedPermissionOutcome::new(option_id.to_owned()),
    ))
}

/// A rule that Claude Code suggests, which would outlive the session if it were passed on unchanged.
pub(crate) fn allow_rule() -> Value {
    json!({
        "type": "addRules",
        "rules": [{"toolName": "Bash", "ruleContent": "ls *"}],
        "behavior": "allow",
        "destination": "localSettings"
    })
}
