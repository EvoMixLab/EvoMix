use agent_client_protocol::v1::schema::{
    Meta, PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionResponse,
};
use serde_json::{Map, Value, json};

use crate::acp::permissions::{
    ALLOW_ONCE, ALLOW_SESSION, CANCELLED_MESSAGE, CHOICE_PREFIX, DEFAULT_DENY_MESSAGE,
    INVALID_OPTION_MESSAGE, INVALID_OUTCOME_MESSAGE, MULTI_QUESTION_GUIDANCE, PermissionContext,
    REASON_META_KEY, REJECT_AND_STOP, REJECT_ONCE, REJECT_WITH_REASON, SUGGESTION_META_KEY,
};

pub fn permission_options(
    tool_name: &str,
    tool_input: &Value,
    suggestions: &[Value],
) -> Vec<PermissionOption> {
    if tool_name == "AskUserQuestion" && !is_unsupported_ask_user(tool_name, tool_input) {
        let mut options = question_choices(tool_input);
        options.push(option(
            REJECT_ONCE,
            "Reject",
            PermissionOptionKind::RejectOnce,
        ));
        options.push(option(
            REJECT_WITH_REASON,
            "Reject with a reason",
            PermissionOptionKind::RejectOnce,
        ));
        return options;
    }

    let mut options = vec![option(
        ALLOW_ONCE,
        "Allow once",
        PermissionOptionKind::AllowOnce,
    )];
    let updates = allow_session_updates(suggestions);
    if let Some(updates) = updates.filter(|_| tool_name != "ExitPlanMode") {
        let meta = Meta::from_iter([(SUGGESTION_META_KEY.to_owned(), json!(updates))]);
        let allow = option(
            ALLOW_SESSION,
            "Allow for this session",
            PermissionOptionKind::AllowAlways,
        );
        options.push(allow.meta(meta));
    }
    options.push(option(
        REJECT_ONCE,
        "Reject",
        PermissionOptionKind::RejectOnce,
    ));
    options.push(option(
        REJECT_WITH_REASON,
        "Reject with a reason",
        PermissionOptionKind::RejectOnce,
    ));
    options.push(option(
        REJECT_AND_STOP,
        "Reject and stop this turn",
        PermissionOptionKind::RejectOnce,
    ));
    options
}

fn option(id: &str, name: &str, kind: PermissionOptionKind) -> PermissionOption {
    PermissionOption::new(
        PermissionOptionId::new(id.to_owned()),
        name.to_owned(),
        kind,
    )
}

fn question_choices(tool_input: &Value) -> Vec<PermissionOption> {
    let mut out = Vec::new();
    if let Some(options) = questions_of(tool_input)
        .and_then(|questions| questions.first())
        .and_then(|question| question.get("options"))
        .and_then(Value::as_array)
    {
        for (index, choice) in options.iter().enumerate() {
            if let Some(label) = choice.get("label").and_then(Value::as_str) {
                out.push(PermissionOption::new(
                    PermissionOptionId::new(format!("{CHOICE_PREFIX}{index}")),
                    label.to_owned(),
                    PermissionOptionKind::AllowOnce,
                ));
            }
        }
    }
    out
}

fn questions_of(tool_input: &Value) -> Option<&Vec<Value>> {
    tool_input.get("questions").and_then(Value::as_array)
}

pub fn allow_session_updates(suggestions: &[Value]) -> Option<Vec<Value>> {
    let mut updates = Vec::new();
    for suggestion in suggestions {
        let is_allow_rule = suggestion.get("type").and_then(Value::as_str) == Some("addRules")
            && suggestion.get("behavior").and_then(Value::as_str) == Some("allow")
            && suggestion
                .get("rules")
                .and_then(Value::as_array)
                .is_some_and(|rules| !rules.is_empty());
        if is_allow_rule && let Some(object) = suggestion.as_object() {
            let mut rewritten = object.clone();
            rewritten.insert(
                "destination".to_owned(),
                Value::String("session".to_owned()),
            );
            updates.push(Value::Object(rewritten));
        }
    }
    if updates.is_empty() {
        None
    } else {
        Some(updates)
    }
}

/// With an input, even the same one, Claude Code goes through its rules again. If one says to ask, it asks
/// once more, but only in its terminal, and waits there.
pub fn allow_decision(
    updated_input: Option<&Value>,
    updated_permissions: Option<Vec<Value>>,
) -> Value {
    let mut decision = Map::new();
    decision.insert("behavior".to_owned(), json!("allow"));
    if let Some(input) = updated_input {
        decision.insert("updatedInput".to_owned(), input.clone());
    }
    if let Some(updates) = updated_permissions {
        decision.insert("updatedPermissions".to_owned(), json!(updates));
    }
    Value::Object(decision)
}

pub fn deny_decision(message: &str, interrupt: bool) -> Value {
    json!({"behavior": "deny", "message": message, "interrupt": interrupt})
}

/// Wraps a decision in Claude Code's official `PermissionRequest` `hookSpecificOutput` nesting.
pub fn permission_hook_reply(decision: Value) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}})
}

pub fn extract_refusal_reason(meta: Option<&Meta>) -> Option<String> {
    meta.and_then(|meta| meta.get(REASON_META_KEY))
        .and_then(Value::as_str)
        .filter(|reason| !reason.is_empty())
        .map(str::to_owned)
}

pub fn decision_for_option(
    option_id: &str,
    reason: Option<&str>,
    context: &PermissionContext,
) -> Value {
    // Claude Code takes a yes to a plan only with its input.
    let input = (context.tool_name == "ExitPlanMode").then_some(&context.tool_input);
    match option_id {
        ALLOW_ONCE => allow_decision(input, None),
        ALLOW_SESSION => allow_decision(input, allow_session_updates(&context.suggestions)),
        REJECT_ONCE => deny_decision(DEFAULT_DENY_MESSAGE, false),
        REJECT_WITH_REASON => deny_decision(
            reason
                .filter(|text| !text.is_empty())
                .unwrap_or(DEFAULT_DENY_MESSAGE),
            false,
        ),
        REJECT_AND_STOP => deny_decision(
            reason
                .filter(|text| !text.is_empty())
                .unwrap_or(DEFAULT_DENY_MESSAGE),
            true,
        ),
        other if context.has_option(other) && other.starts_with(CHOICE_PREFIX) => {
            choice_decision(other, &context.tool_input)
        }
        _ => deny_decision(INVALID_OPTION_MESSAGE, false),
    }
}

fn choice_decision(option_id: &str, tool_input: &Value) -> Value {
    let Some((question_text, label)) = resolve_choice(option_id, tool_input) else {
        return deny_decision(INVALID_OPTION_MESSAGE, false);
    };
    let mut updated_input = tool_input.clone();
    if let Some(object) = updated_input.as_object_mut() {
        let mut answers = object
            .get("answers")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        answers.insert(question_text.to_owned(), Value::String(label.to_owned()));
        object.insert("answers".to_owned(), Value::Object(answers));
    }
    allow_decision(Some(&updated_input), None)
}

fn resolve_choice<'a>(option_id: &'a str, tool_input: &'a Value) -> Option<(&'a str, &'a str)> {
    let index: usize = option_id.strip_prefix(CHOICE_PREFIX)?.parse().ok()?;
    let questions = questions_of(tool_input)?;
    let question_obj = (questions.len() == 1).then(|| &questions[0])?;
    let question_text = question_obj.get("question")?.as_str()?;
    let label = question_obj
        .get("options")?
        .as_array()?
        .get(index)?
        .get("label")?
        .as_str()?;
    if question_text.is_empty() || label.is_empty() {
        return None;
    }
    Some((question_text, label))
}

pub fn decision_from_response(
    response: &RequestPermissionResponse,
    context: &PermissionContext,
) -> Value {
    match &response.outcome {
        RequestPermissionOutcome::Selected(selected) => {
            let option_id = selected.option_id.0.as_ref();
            if !context.has_option(option_id) {
                tracing::warn!("permission response named an option the request did not offer");
                return deny_decision(INVALID_OPTION_MESSAGE, false);
            }
            let reason = extract_refusal_reason(response.meta.as_ref());
            decision_for_option(option_id, reason.as_deref(), context)
        }
        RequestPermissionOutcome::Cancelled => deny_decision(CANCELLED_MESSAGE, false),
        _ => deny_decision(INVALID_OUTCOME_MESSAGE, false),
    }
}

/// True for `AskUserQuestion` shapes outside M1's single non-multi-select native dialog support.
pub fn is_unsupported_ask_user(tool_name: &str, tool_input: &Value) -> bool {
    if tool_name != "AskUserQuestion" {
        return false;
    }
    let Some(questions) = questions_of(tool_input) else {
        return true;
    };
    if questions.len() != 1 {
        return true;
    }
    let question = &questions[0];
    let has_question_text = question
        .get("question")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    if !has_question_text {
        return true;
    }
    let options_valid = question
        .get("options")
        .and_then(Value::as_array)
        .is_some_and(|options| {
            !options.is_empty()
                && options.iter().all(|option| {
                    option
                        .get("label")
                        .and_then(Value::as_str)
                        .is_some_and(|label| !label.is_empty())
                })
        });
    if !options_valid {
        return true;
    }
    // `multiSelect` absent/null treated leniently as false; explicit true or non-bool is unsupported.
    !matches!(
        question.get("multiSelect"),
        None | Some(Value::Null) | Some(Value::Bool(false))
    )
}

pub fn multi_question_deny_reply() -> Value {
    permission_hook_reply(deny_decision(MULTI_QUESTION_GUIDANCE, false))
}
