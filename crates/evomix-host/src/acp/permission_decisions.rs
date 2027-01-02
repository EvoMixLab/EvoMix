//! What Claude Code gets for each answer of the client.

use agent_client_protocol::v1::schema::{
    Meta, RequestPermissionOutcome, RequestPermissionResponse,
};
use serde_json::{Map, Value, json};

use crate::acp::permission_options::questions_of;
use crate::acp::permissions::{
    ALLOW_EDITS, ALLOW_FOLDER, ALLOW_ONCE, ALLOW_SESSION, ALSO_ALLOW_META_KEY, CANCELLED_MESSAGE,
    CHOICE_PREFIX, DEFAULT_DENY_MESSAGE, INVALID_OPTION_MESSAGE, INVALID_OUTCOME_MESSAGE,
    MULTI_QUESTION_GUIDANCE, PermissionContext, REASON_META_KEY, REJECT_AND_STOP, REJECT_ONCE,
    REJECT_WITH_REASON,
};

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

/// The input of `AskUserQuestion` with the answers of the person. Claude can fill in both fields itself, and would
/// read that as what the person has said.
pub(crate) fn with_answers(
    input: &Value,
    answers: Map<String, Value>,
    annotations: Map<String, Value>,
) -> Value {
    let mut input = input.clone();
    if let Some(fields) = input.as_object_mut() {
        fields.insert("answers".to_owned(), Value::Object(answers));
        fields.remove("annotations");
        if !annotations.is_empty() {
            fields.insert("annotations".to_owned(), Value::Object(annotations));
        }
    }
    input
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
    if !context.has_option(option_id) {
        return deny_decision(INVALID_OPTION_MESSAGE, false);
    }
    let reason = reason.filter(|text| !text.is_empty());
    let reason = reason.unwrap_or(DEFAULT_DENY_MESSAGE);
    match option_id {
        REJECT_ONCE => deny_decision(DEFAULT_DENY_MESSAGE, false),
        REJECT_WITH_REASON => deny_decision(reason, false),
        REJECT_AND_STOP => deny_decision(reason, true),
        ALLOW_ONCE | ALLOW_SESSION | ALLOW_EDITS | ALLOW_FOLDER => allowed(&[option_id], context),
        choice if choice.starts_with(CHOICE_PREFIX) => choice_decision(choice, &context.tool_input),
        _ => deny_decision(INVALID_OPTION_MESSAGE, false),
    }
}

/// A yes to all of these options at once.
fn allowed(option_ids: &[&str], context: &PermissionContext) -> Value {
    // Claude Code takes a yes to a plan only with its input.
    let input = (context.tool_name == "ExitPlanMode").then_some(&context.tool_input);
    let options = context.options.iter().map(|option| &*option.option_id.0);
    let chosen = options.filter(|id| option_ids.contains(id));
    let updates: Vec<Value> = chosen
        .filter_map(|id| context.lasting_updates(id))
        .flatten()
        .cloned()
        .collect();
    allow_decision(input, (!updates.is_empty()).then_some(updates))
}

fn choice_decision(option_id: &str, tool_input: &Value) -> Value {
    let Some((question_text, label)) = resolve_choice(option_id, tool_input) else {
        return deny_decision(INVALID_OPTION_MESSAGE, false);
    };
    let answers = Map::from_iter([(question_text.to_owned(), json!(label))]);
    let answered = with_answers(tool_input, answers, Map::new());
    allow_decision(Some(&answered), None)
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
            let meta = response.meta.as_ref();
            // A refusal stays as it is, whatever else the client names.
            let is_refusal =
                [REJECT_ONCE, REJECT_WITH_REASON, REJECT_AND_STOP].contains(&option_id);
            let others = also_allowed(meta.filter(|_| !is_refusal), context);
            let (true, Some(mut chosen)) = (context.has_option(option_id), others) else {
                tracing::warn!("permission response named an option the request did not offer");
                return deny_decision(INVALID_OPTION_MESSAGE, false);
            };
            let is_lasting = context.lasting_updates(option_id).is_some();
            if option_id == ALLOW_ONCE || is_lasting {
                chosen.push(option_id);
                return allowed(&chosen, context);
            }
            let reason = extract_refusal_reason(meta);
            decision_for_option(option_id, reason.as_deref(), context)
        }
        RequestPermissionOutcome::Cancelled => deny_decision(CANCELLED_MESSAGE, false),
        _ => deny_decision(INVALID_OUTCOME_MESSAGE, false),
    }
}

/// The options that count besides the selected one. `None` if one of them allows nothing for the session.
fn also_allowed<'meta>(
    meta: Option<&'meta Meta>,
    context: &PermissionContext,
) -> Option<Vec<&'meta str>> {
    let named = meta.and_then(|meta| meta.get(ALSO_ALLOW_META_KEY));
    let Some(named) = named.filter(|named| !named.is_null()) else {
        return Some(Vec::new());
    };
    let is_offered = |id: &&str| context.lasting_updates(id).is_some();
    let ids = named.as_array()?.iter();
    ids.map(|id| id.as_str().filter(is_offered)).collect()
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
